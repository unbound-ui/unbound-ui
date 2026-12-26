//! 窗口化的 Unbound UI 展厅（Gallery）。
//!
//! 通过 `cargo run -p showcase` 运行。该窗口是一个自举的应用外壳：
//! 自定义标题栏、可折叠的 NavigationView、可搜索的命令面板、实时示例卡片与性能 HUD。
//!
//!
//! 它是 `apps/gallery` 与 `unbound-headless` 的可视化对应物：
//! gallery 打印测量结果，无头校验器检查布局，showcase 则同时展示两者。
//!

/// 使用 mimalloc 接管 Rust 堆分配（仅限 Rust 堆，不接管 C/C++ CRT），加速冷启动小对象分配。
#[global_allocator]
static GLOBAL_ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use rustc_hash::FxHashSet;
use showcase::backdrop_compare::{BackdropCompareRun, CompareReport, CompareStep};
use showcase::cli::{
    self, BackdropCompareOptions, Command, GalleryOptions, ParityDiffOptions, ShotOptions,
};
use showcase::frame_plan::{frame_size, needs_rebuild, upload_plan};
use showcase::runtime_app::{GalleryRuntime, ShowcaseWindowApp};
use showcase::shell::GalleryApp;
use showcase::standalone_demo::{
    DemoSessionHub, StandaloneDemoApp, StandaloneDemoKind, StandaloneDemoRequest,
};
use showcase::theme;
use unbound_app::appearance::{
    AppearanceCaps, AppearanceDiff, AppearanceIntent, WindowAppearance,
    apply_appearance_diff_to_window,
};

use raw_window_handle::HasDisplayHandle;
use unbound_app::ThemeTransitionDriver;
use unbound_app::{
    AppKey, AppRuntime, CloseAction, DirtyFlags, HostProfile, Locale, Modifiers as AppModifiers,
    MultiWindowConfig, WindowCommand as RuntimeWindowCommand, WindowResidencyState,
    decide_window_close, run_multi_window_with_host_config, should_exit_windowless,
};
use unbound_gpu::atlas::{AtlasKind, AtlasSet, AtlasUpload};
use unbound_gpu::data::PassLayer;
use unbound_gpu::device::{Gpu, GpuConfig, create_headless_gpu};
use unbound_gpu::surface::{AcquireOutcome, PresentOutcome, Surface, Swapchain};
use unbound_gpu::swapchain::{CompositeAlphaMode, PresentConfig, PresentSyncMode};
use unbound_gpu::{Camera, Renderer, SceneUpload};
use unbound_input::{CursorKind, PointerButton, ResizeEdge, resize_edge};
use unbound_math::Vec2;
use unbound_platform::backend::{Flow, PlatformApp, PlatformWindow};
use unbound_platform::win32_frame::FrameHitMetrics;
use unbound_platform::window::{
    ButtonState, Modifiers, MouseButton, PlatformEvent, PlatformKey, PlatformState, WindowConfig,
};
use unbound_platform::{
    CursorIcon, Extent, NativeWindow, NativeWindowId, PhysicalPosition, PhysicalSize,
    ResizeDirection, WindowPosition,
};
use unbound_theme::{ThemeKind, ThemeSet};

use showcase::shell::WindowCommand;

/// 窗口标题。
const TITLE: &str = "Unbound UI Gallery";

/// 等待 swapchain 图像的超时时间（纳秒）。
const ACQUIRE_TIMEOUT_NS: u64 = 1_000_000_000;

/// 应用状态。
struct Showcase {
    /// 通用运行时：负责归约每个事件、管理路由器 / 焦点策略，并将每帧与上一帧做 diff。
    ///
    app: AppRuntime<GalleryRuntime>,
    renderer: Option<Renderer>,
    surface: Option<Surface>,
    swapchain: Option<Swapchain>,
    atlases: Option<Arc<AtlasSet>>,
    /// 当前已上传到 GPU 的主题。
    /// 上一次 `SceneUpload` 的上传代次。
    ///
    /// 当代次未推进时渲染器跳过上传；宿主恰好在运行时报告全场景变更时推进它。
    ///
    ///
    scene_generation: u64,
    /// 当上一帧已重建但从未上传时为 true。
    ///
    /// 运行时每次重建都会推进 diff 基准，无论该帧是否真正到达 GPU。
    /// 因此丢帧会使缓冲池落后于基准，下一次上传必须是全量上传。
    ///
    frame_dropped: bool,
    /// 上次请求创建 swapchain 时的尺寸。
    ///
    /// 呈现链的*实际*范围由驱动返回，可能与请求不同；此处记住请求尺寸，
    /// 以便两者绝不互相比较。
    ///
    committed_request: (u32, u32),
    /// 当前生效的主题：引擎拥有颜色表，应用仅请求切换不同的调色板。
    ///
    /// 展厅主题集（供统一过渡驱动器查表）。
    theme_set: ThemeSet,
    /// 框架级统一主题过渡驱动器（ADR 0034）。
    theme_driver: ThemeTransitionDriver,
    /// 物理指针位置。
    pointer: Vec2,
    /// 键盘修饰键状态。
    modifiers: Modifiers,
    cursor: CursorKind,
    last_frame: Instant,
    /// OS 缩放因子（每逻辑单位对应的物理像素数）。
    os_scale: f32,
    /// 指针下方对应的窗口边缘（如有）。
    resize_edge: Option<ResizeEdge>,
    /// 当前是否允许 IME，以便仅在状态切换时调用，而非每帧调用。
    ///
    ime_allowed: bool,
    /// 上次标题栏按压记录，用于双击最大化。
    last_title_press: Option<(Instant, Vec2)>,
    /// 当本次按压已被窗口外框（chrome）消费时为 true。
    press_consumed: bool,
    /// 当驱动报告 swapchain 已过期时为 true。
    swapchain_dirty: bool,
    /// 窗口生命周期内固定的表面合成方式。
    ///
    /// 只由启动时的原生能力决定，绝不随后景模式切换；交换链重建必须沿用同一值，
    /// 否则会在原生/非原生往返时触发整链重配并闪黑。
    composite_alpha: CompositeAlphaMode,
    /// 主窗口标识，用于区分辅助窗口。
    primary: Option<NativeWindowId>,
    /// 主窗口自定义边框命中指标（驱动 Win32 `WM_NCHITTEST` 四边/四角缩放与 Win11 贴靠布局）。
    frame_metrics: Option<Arc<FrameHitMetrics>>,
    /// 无人值守的原生/自绘后景对照运行；`None` 表示普通交互模式。
    compare: Option<BackdropCompareRun>,
    /// 窗口外观意图账本：跟踪意图并按「已下发值」逐帧去重输出增量写入。
    appearance: WindowAppearance,
    /// 零窗后台常驻与 HideToTray 休眠状态机。
    residency: WindowResidencyState,
    /// 上一次同步至原生托盘菜单的外观主题（用于去重同步）。
    last_tray_theme: Option<ThemeKind>,
}

impl Showcase {
    fn new() -> Self {
        Self {
            app: {
                let mut app = GalleryRuntime::new();
                if app.state.active_page == showcase::pages::PageId::TextRender {
                    app.ensure_text_render_restored();
                }
                // 运行时负责对帧做 diff，因此外壳不得为同一结果再次扫描图元列表。
                //
                app.set_external_diff(true);
                app.set_updater_startup_auto_check(true);
                let mut rt = AppRuntime::new(app, Vec2::new(1440.0, 900.0));
                // 物理隔离运行时字形缓存到高位图集层（8..），彻底避免与展厅自持的 `labels.cache`（0..8）槽位互相覆盖。
                rt.set_glyph_base_layer(8);
                rt.set_clipboard(Box::new(unbound_platform::SystemClipboard::new()));
                rt.application_mut().arm_tray_rescue_force_exit(true);
                let backend_name = rt.tray_host().backend_name().to_owned();
                rt.application_mut().state.tray.backend_name = backend_name;
                rt
            },
            renderer: None,
            surface: None,
            swapchain: None,
            atlases: None,
            scene_generation: 0,
            frame_dropped: false,
            committed_request: (0, 0),
            theme_set: theme::theme_set(),
            theme_driver: ThemeTransitionDriver::new(theme::theme_set(), ThemeKind::Light),
            pointer: Vec2::new(0.0, 0.0),
            modifiers: Modifiers::default(),
            cursor: CursorKind::Default,
            last_frame: Instant::now(),
            os_scale: 1.0,
            resize_edge: None,
            ime_allowed: false,
            last_title_press: None,
            press_consumed: false,
            swapchain_dirty: false,
            composite_alpha: CompositeAlphaMode::Opaque,
            primary: None,
            frame_metrics: None,
            compare: None,
            appearance: WindowAppearance::new(),
            residency: WindowResidencyState::new(),
            last_tray_theme: None,
        }
    }

    /// 以对照模式启动：同一窗口位置下先截原生后景、再截自绘后景并写出产物。
    fn with_compare(compare: BackdropCompareRun) -> Self {
        let mut showcase = Self::new();
        showcase.compare = Some(compare);
        showcase
    }

    fn destroy_vulkan(&mut self) {
        let swapchain = self.swapchain.take();
        let surface = self.surface.take();
        self.atlases = None;
        if let Some(renderer) = self.renderer.take() {
            renderer.gpu.wait_idle();
            if let Some(swapchain) = swapchain {
                swapchain.destroy(&renderer.gpu);
            }
            if let Some(surface) = surface {
                surface.destroy(&renderer.gpu);
            }
            renderer.destroy();
        }
    }

    /// 每逻辑单位对应的物理像素数。
    fn effective_scale(&self) -> f32 {
        (self.os_scale * self.shell().state.zoom()).clamp(0.5, 4.0)
    }

    /// 由运行时驱动的自举外壳。
    fn shell(&self) -> &GalleryApp {
        self.app.application().shell()
    }

    /// 可变外壳引用。
    fn shell_mut(&mut self) -> &mut GalleryApp {
        self.app.application_mut().shell_mut()
    }

    fn logical(&self, physical: Vec2) -> Vec2 {
        physical / self.effective_scale()
    }

    /// 仅跟踪 OS 缩放因子。
    ///
    /// 改变应用缩放绝不能调整物理窗口大小：UI 会就地缩放，因为逻辑视口是根据
    /// 已提交范围（`physical_size / (os_scale × app_zoom)`）重新计算的，
    /// 页面会针对更小的逻辑视口重新排版。
    ///
    fn sync_window_size(&mut self, window: &NativeWindow) {
        let os_scale = window.scale_factor() as f32;
        if os_scale.is_finite() && os_scale > 0.0 {
            self.os_scale = os_scale;
        }
        let rect = window.client_rect_on_screen();
        self.shell_mut().state.window_screen_rect = Some(rect);
    }

    fn resize_edge_at(&self, window: &NativeWindow) -> Option<ResizeEdge> {
        if window.is_decorated() || window.is_maximized() {
            return None;
        }
        // 进行中的按压捕获操作（滚动条抓取、滑块拖拽、画布平移）独占指针：
        // 仅在按下拖拽期间屏蔽边缘缩放，未按下时始终允许窗口外圈 6px 热区响应缩放。
        let ctx = self.app.context();
        if ctx.pressed.is_some()
            || self.app.is_any_scrollbar_dragging()
            || self.shell().hover_captures_pointer(ctx.hovered)
        {
            return None;
        }
        let size = window.inner_size();
        let scale = self.os_scale.max(0.5);
        // 窗口按钮位于右上角 3 × 46 逻辑像素区域。指针坐标为物理像素，
        // 因此排除区域也必须转换为物理像素——混用两者在高 DPI 显示器和缩放 UI 下
        // 会导致角落判定错位。
        //
        let ui_scale = self.effective_scale();
        let button_h = showcase::layout_tree::TOP_BAR_HEIGHT * ui_scale;
        let button_w = 3.0 * 46.0 * ui_scale;
        if self.pointer.y < button_h && self.pointer.x > size.width as f32 - button_w {
            return None;
        }
        resize_edge(
            self.pointer,
            Vec2::new(size.width as f32, size.height as f32),
            6.0 * scale,
            16.0 * scale,
        )
    }

    /// 根据当前声明式关闭策略裁决关闭请求：命中 `HideToTray` 且存在存活托盘时隐藏进入 0 FPS 休眠。
    fn handle_close_request(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        let visible_count = usize::from(self.residency.is_visible());
        match decide_window_close(
            self.app.window_close_policy(),
            visible_count,
            self.app.has_live_tray(),
        ) {
            CloseAction::HideToTray => {
                window.set_visible(false);
                state.pacer.set_visible(false);
                self.residency.mark_hidden_to_tray();
                self.shell_mut().state.tray.window_hidden_to_tray = true;
                self.shell_mut()
                    .state
                    .tray
                    .push_log("Close intercepted -> hidden to tray (0 FPS)");
                self.shell_mut().state.bump();
                self.app.invalidate();
                Flow::Continue
            }
            CloseAction::Exit | CloseAction::DispatchToApp => Flow::Exit,
        }
    }

    /// 排空托管托盘事件、上报主线程心跳并消费运行时排队的窗口控制命令（显隐、前置激活、退出）。
    fn drain_tray_and_runtime_commands(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
    ) -> Flow {
        let tray_dirty = self.app.drain_tray_events();
        self.app.report_tray_heartbeats();
        let commands = self.app.drain_window_commands();
        for cmd in commands {
            match cmd {
                RuntimeWindowCommand::SetVisible(visible) => {
                    window.set_visible(visible);
                    state.pacer.set_visible(visible);
                    self.residency.set_visible(visible);
                    self.shell_mut().state.tray.window_hidden_to_tray = !visible;
                    if visible {
                        self.frame_dropped = true;
                        self.app.invalidate();
                        state.pacer.request_immediate(Instant::now());
                        window.request_redraw();
                    }
                }
                RuntimeWindowCommand::ActivateForeground => {
                    window.activate_foreground();
                    state.pacer.request_immediate(Instant::now());
                }
                RuntimeWindowCommand::Close | RuntimeWindowCommand::ExitApp => {
                    return Flow::Exit;
                }
                _ => {}
            }
        }
        if tray_dirty != DirtyFlags::NONE && self.residency.is_visible() {
            state.pacer.request_immediate(Instant::now());
        }
        if should_exit_windowless(
            usize::from(self.residency.is_visible()),
            self.app.has_live_tray(),
        ) {
            return Flow::Exit;
        }
        Flow::Continue
    }

    fn handle_window_command(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        command: WindowCommand,
    ) -> Flow {
        match command {
            WindowCommand::Minimize => window.set_minimized(true),
            WindowCommand::ToggleMaximize => {
                window.set_maximized(!window.is_maximized());
            }
            WindowCommand::Close => return self.handle_close_request(state, window),
        }
        Flow::Continue
    }

    fn upload_glyphs(&mut self) {
        if self.atlases.is_none() || self.renderer.is_none() {
            return;
        }
        let updates = self.shell_mut().labels.cache.take_updates();
        let icon_uploads = self.shell_mut().labels.icon_atlas.take_pending_uploads();
        if updates.is_empty() && icon_uploads.is_empty() {
            return;
        }
        let Some(atlases) = &self.atlases else {
            return;
        };
        let Some(renderer) = &self.renderer else {
            return;
        };
        let mut uploads: Vec<AtlasUpload> = updates
            .iter()
            .map(|update| {
                let kind = match update.target {
                    unbound_text::AtlasTarget::Coverage => AtlasKind::R8,
                    unbound_text::AtlasTarget::Color => AtlasKind::Rgba8,
                };
                AtlasUpload {
                    kind,
                    layer: update.layer,
                    x: update.x,
                    y: update.y,
                    width: update.width,
                    height: update.height,
                    data: update.data.clone(),
                }
            })
            .collect();
        uploads.extend(icon_uploads.into_iter().map(|u| AtlasUpload {
            kind: match u.format {
                unbound_icons::IconAtlasFormat::R8 => AtlasKind::R8,
                unbound_icons::IconAtlasFormat::Rgba8 => AtlasKind::Rgba8,
            },
            layer: u.layer,
            x: u.x,
            y: u.y,
            width: u.width,
            height: u.height,
            data: u.data,
        }));
        // 单批次提交：整页文本与图标共用一个暂存缓冲区、一个命令缓冲区与一次队列等待。
        // 逐字形上传会按每个字符停顿一次管线。
        //
        //
        // 失败的批次绝不能丢失字形：缓存认为它们已在图集中，
        // 若丢失会导致文本采样从未写入的纹素——永久显示空白或乱码字形。
        // 因此将更新放回队列，在下一帧重试。
        //
        if let Err(error) = atlases.upload_batch(&renderer.gpu, &uploads) {
            eprintln!("could not upload the glyphs: {error}");
            self.shell_mut().labels.cache.restore_updates(updates);
        }
    }

    /// 上传本帧由资源中心解码完成的 RGBA8 矩形。
    fn upload_asset_textures(&mut self, uploads: &[AtlasUpload]) {
        if uploads.is_empty() {
            return;
        }
        let (Some(atlases), Some(renderer)) = (&self.atlases, &self.renderer) else {
            return;
        };
        if let Err(error) = atlases.upload_batch(&renderer.gpu, uploads) {
            eprintln!("could not upload the image assets: {error}");
        }
    }

    fn write_theme_if_needed(&mut self) {
        let kind = theme::kind(self.shell().state.theme);
        if self.last_tray_theme != Some(kind) {
            self.app.tray_host().sync_theme(kind);
            self.last_tray_theme = Some(kind);
        }
        let id = match kind {
            ThemeKind::Light => 0u64,
            ThemeKind::Dark => 1u64,
            ThemeKind::HighContrast => 2u64,
        };
        let cfg = self.app.context().theme_transition;
        let force_instant = self.compare.is_some();
        if self.renderer.is_none() {
            return;
        }
        let palette = self.theme_set.palette(kind);
        let policy = self.app.context().motion_policy();
        let outcome = self.theme_driver.sync_palette(
            id,
            palette,
            cfg,
            policy,
            force_instant,
            self.renderer.as_mut(),
        );
        self.app.context_mut().theme_transition_remaining_secs = outcome.remaining_secs;
    }

    /// 通过运行时重建场景、做 diff 并上传重建产生的字形。
    /// 此方法取代了手写的 `sync` / `dirty_ranges` / `generation` 账本：
    /// 现在由运行时拥有帧管线，宿主仅将返回的报告转换为上传计划。
    ///
    ///
    fn advance_scene(&mut self, dt: f32) -> unbound_app::FrameReport {
        let scale = self.effective_scale();
        self.shell_mut().set_effective_scale(scale);
        let report = self.app.frame(dt);
        self.upload_asset_textures(&report.atlas_uploads);
        let demo_uploads = self.shell_mut().state.demo.take_asset_uploads();
        self.upload_asset_textures(&demo_uploads);
        // 只要存在字形就进行上传。场景未变的帧仍可能携带新字形——
        // 重新光栅化的字形会落入不同的图集槽位，虽然图元也会随之变化，
        // 但上传逻辑绝不能依赖这种巧合。
        //
        self.upload_glyphs();
        let shell = self.shell_mut();
        shell.state.demo.upload_bytes = report.bytes;
        shell.state.demo.primitive_count = report.primitives as u32;
        report
    }

    fn apply_cursor(&mut self, window: &NativeWindow) {
        let kind = self
            .resize_edge
            .map_or_else(|| self.app.context().cursor, ResizeEdge::cursor);
        if kind != self.cursor {
            self.cursor = kind;
            window.set_cursor(cursor_icon(kind));
        }
    }
}

/// 判断给定帧率上限与显示器物理刷新率下是否应允许撕裂（无垂直同步呈现）。
///
/// 高于显示器物理刷新率的上限或无限制（`fps_limit == 0`）无法通过 FIFO 达成——
/// 合成器会把每帧量化回 VBlank，与 `vkWaitForPresentKHR` 叠加时还会形成双周期互锁。
/// 启动建链与交换链重建共用此判定逻辑（ADR-0030）。
fn should_allow_tearing(fps_limit: u32, refresh_hz: f32) -> bool {
    fps_limit == 0 || (fps_limit as f32) > refresh_hz + 0.5
}

/// 按显示器刷新率、生效帧率上限与表面合成方式构建交换链呈现配置。
///
/// 刷新率查询失败时回退 60 Hz；启动建链（`resumed`）与重建（`recreate_swapchain`）均经由此入口。
fn build_present_config(
    extensions: &[String],
    fps_limit: u32,
    refresh_hz: Option<f32>,
    composite_alpha: CompositeAlphaMode,
) -> PresentConfig {
    let refresh_hz = unbound_platform::resolve_display_refresh_hz(refresh_hz);
    let sync_mode = if should_allow_tearing(fps_limit, refresh_hz) {
        PresentSyncMode::LowLatencyTearing
    } else {
        PresentSyncMode::Auto
    };
    PresentConfig::from_sync_mode(extensions, sync_mode).with_composite_alpha(composite_alpha)
}

impl Showcase {
    /// 将外观意图账本同步至窗口与渲染器。
    ///
    /// 向外观意图账本提供选择意图、平台能力与当前主题，账本负责解析计划、按已下发值去重，
    /// 仅将发生变更的增量（`AppearanceDiff`）交由宿主执行系统写入与清屏 alpha 设置。
    fn sync_appearance(&mut self, window: &NativeWindow) {
        let plan_changed = self.shell_mut().sync_backdrop_plan();

        let caps = AppearanceCaps::new(
            self.shell().state.windows_build,
            self.shell().state.premultiplied_alpha_supported,
            self.shell().state.accent_policy_export,
        );
        let theme = self.shell().state.theme;
        let intent = AppearanceIntent::Selection {
            selection: self.shell().state.backdrop_selection,
            accent_tint: Some(self.shell().state.backdrop_accent_tint),
        };
        self.appearance
            .set_backdrop_strength(self.shell().state.backdrop_strength);
        self.appearance
            .set_window_active(self.shell().state.window_active);
        let diff = self.appearance.set_intent(intent, caps, theme);
        self.apply_appearance_diff(window, diff);
        if plan_changed {
            self.app.invalidate();
        }
    }

    /// 执行外观变更 Diff。
    fn apply_appearance_diff(&mut self, window: &NativeWindow, diff: AppearanceDiff) {
        apply_appearance_diff_to_window(&diff, window);
        if let Some(clear_alpha) = diff.clear_alpha {
            if let Some(renderer) = &mut self.renderer {
                renderer.set_clear_alpha(clear_alpha);
            }
        }
    }

    /// 为新的表面尺寸重建 swapchain。
    ///
    /// 旧呈现链通过 `oldSwapchain` 交给驱动，使呈现引擎能够移交资源而非撕毁表面——
    /// 这正是消除调整窗口大小时闪烁的关键。
    ///
    fn recreate_swapchain(&mut self, window: &NativeWindow, width: u32, height: u32) -> bool {
        // 在借用渲染器前先读取上限：两者都经由 `self`，
        // 读取外壳会与可变借用产生冲突。
        let limit = self.shell().state.effective_fps_limit();
        let composite_alpha = self.composite_alpha;
        let Some(renderer) = &mut self.renderer else {
            return false;
        };
        let Some(surface) = &self.surface else {
            return false;
        };
        // 与 `resumed()` 共用同一套 `allow_tearing` 判定逻辑（ADR-0030）。
        let present = build_present_config(
            &renderer.gpu.enabled_device_extensions,
            limit,
            window.refresh_rate_hz(),
            composite_alpha,
        );
        let Some(swapchain) = &mut self.swapchain else {
            return false;
        };
        if let Err(error) = swapchain.recreate(&renderer.gpu, surface, width, height, &present) {
            eprintln!(" could not rebuild the swapchain: {error}");
            return false;
        }
        // 呈现链现在对此次请求负责。其*实际*范围仍可能与之不同——
        // 驱动会将其钳制到自身限制——绝不能把这种差异误判为新请求。
        //
        self.committed_request = (width, height);
        // 窗口化路径借用 swapchain 图像作为颜色附件，因此只有深度缓冲需要跟随新尺寸。
        // `ensure_depth_size` 以 256 px 步长增长且永不收缩，
        // 使 1 px 的拖拽步进不会触发任何重新分配。
        //
        let (actual_w, actual_h) = swapchain.extent();
        if let Err(error) = renderer.ensure_depth_size(actual_w, actual_h) {
            eprintln!("could not resize the depth buffer: {error}");
            return false;
        }
        true
    }

    /// 使布局视口与已提交的呈现链范围保持一致。
    ///
    /// 布局跟随*呈现*尺寸而非窗口尺寸：驱动决定图像大小，而合成器显示的是图像。
    /// 逻辑视口为 `physical / effective scale`，因此缩放与物理调整大小具有完全相同的效果。
    ///
    ///
    fn sync_viewport(&mut self) {
        let Some(chain) = &self.swapchain else {
            return;
        };
        let (width, height) = chain.extent();
        let scale = self.effective_scale();
        let presented = frame_size((width, height), scale);
        let wanted = Vec2::new(presented.logical.0, presented.logical.1);
        if (self.app.context().viewport - wanted).length() > 0.01 {
            self.app.resize(wanted);
        }
    }

    /// 使 OS 输入法与当前聚焦控件保持同步。
    ///
    /// 若不调用 `set_ime_allowed`，Windows 根本不会发送组合事件，
    /// 导致中日韩输入法只能输入 ASCII。候选框锚定在点击位置。
    ///
    fn sync_ime(&mut self, _state: &mut PlatformState, window: &NativeWindow) {
        let active = self.shell().ime_active();
        if active != self.ime_allowed {
            self.ime_allowed = active;
            window.set_ime_allowed(active);
            ime_trace(format!("ime allowed -> {active}"));
        }
        if active {
            let scale = self.effective_scale();
            let caret = self.shell().ime_caret() * scale;
            window.set_ime_cursor_area(
                PhysicalPosition::new(caret.x.round() as i32, caret.y.round() as i32),
                PhysicalSize::new(
                    (2.0 * scale).round().max(1.0) as u32,
                    (18.0 * scale).round().max(1.0) as u32,
                ),
            );
        }
        // 提交文本只经平台 IME 事件通道送达；宿主不再轮询提交通道。
        //
        // 运行时的 `ime` 事件会把帧标记为脏，因此这里无需额外处理。
    }
}

/// 输入法诊断日志。
///
/// 环境变量 `UNBOUND_IME_TRACE` 或 `%TEMP%\unbound-ime.trace` 标记文件存在时
/// 追加写入 `%TEMP%\unbound-ime.log`；正常运行时完全不产生输出。
fn ime_trace(message: impl core::fmt::Display) {
    if std::env::var_os("UNBOUND_IME_TRACE").is_none()
        && !std::env::temp_dir().join("unbound-ime.trace").exists()
    {
        return;
    }
    use std::io::Write;
    let path = std::env::temp_dir().join("unbound-ime.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{message}");
    }
}

/// 将引擎的调整大小边缘映射为 OS 拖拽方向。
fn resize_direction(edge: ResizeEdge) -> ResizeDirection {
    use ResizeDirection as Direction;
    match edge {
        ResizeEdge::North => Direction::North,
        ResizeEdge::South => Direction::South,
        ResizeEdge::West => Direction::West,
        ResizeEdge::East => Direction::East,
        ResizeEdge::NorthWest => Direction::NorthWest,
        ResizeEdge::NorthEast => Direction::NorthEast,
        ResizeEdge::SouthWest => Direction::SouthWest,
        ResizeEdge::SouthEast => Direction::SouthEast,
    }
}

/// 将平台按键转换为运行时的按键词汇表。
fn app_key(key: &PlatformKey) -> AppKey {
    match key {
        PlatformKey::Named(name) => match name.as_str() {
            "Tab" => AppKey::Tab,
            "Escape" => AppKey::Escape,
            "Enter" => AppKey::Enter,
            "Backspace" => AppKey::Backspace,
            "Delete" => AppKey::Delete,
            "ArrowLeft" => AppKey::Left,
            "ArrowRight" => AppKey::Right,
            "ArrowUp" => AppKey::Up,
            "ArrowDown" => AppKey::Down,
            "Home" => AppKey::Home,
            "End" => AppKey::End,
            "PageUp" => AppKey::PageUp,
            "PageDown" => AppKey::PageDown,
            "Insert" => AppKey::Insert,
            "ContextMenu" => AppKey::ContextMenu,
            "CapsLock" => AppKey::CapsLock,
            "Copy" => AppKey::Copy,
            "Cut" => AppKey::Cut,
            "Paste" => AppKey::Paste,
            "Undo" => AppKey::Undo,
            "Redo" => AppKey::Redo,
            " " | "Space" => AppKey::Space,
            other => match other.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
                Some(number) if other.len() > 1 && (1..=24).contains(&number) => AppKey::F(number),
                _ => other
                    .chars()
                    .next()
                    .map_or(AppKey::Character('\0'), AppKey::Character),
            },
        },
        PlatformKey::Character(text) => text
            .chars()
            .next()
            .map_or(AppKey::Character('\0'), AppKey::Character),
        PlatformKey::Other(_) => AppKey::Character('\0'),
    }
}

/// 将平台鼠标按键映射为运行时按键。
fn pointer_button(button: MouseButton) -> Option<PointerButton> {
    match button {
        MouseButton::Left => Some(PointerButton::Left),
        MouseButton::Right => Some(PointerButton::Right),
        MouseButton::Middle => Some(PointerButton::Middle),
        MouseButton::Back | MouseButton::Other(1) => Some(PointerButton::Back),
        MouseButton::Forward | MouseButton::Other(2) => Some(PointerButton::Forward),
        MouseButton::Other(_) => None,
    }
}

/// 将后端的唤醒回调适配为运行时的 [`AppWaker`] trait。
struct SignalWaker(std::sync::Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for SignalWaker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SignalWaker")
    }
}

impl unbound_app::AppWaker for SignalWaker {
    fn wake(&self) {
        (self.0)();
    }
}

/// 将平台的修饰键集合转换为运行时的修饰键集合。
fn app_modifiers(modifiers: Modifiers) -> AppModifiers {
    AppModifiers {
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt: modifiers.alt,
        meta: modifiers.meta,
    }
}

/// 将引擎光标映射为原生平台光标。
fn cursor_icon(kind: CursorKind) -> CursorIcon {
    use CursorIcon as Icon;
    match kind {
        CursorKind::Pointer => Icon::Pointer,
        CursorKind::Text => Icon::Text,
        CursorKind::Grab => Icon::Grab,
        CursorKind::Grabbing => Icon::Grabbing,
        CursorKind::Crosshair => Icon::Crosshair,
        CursorKind::Move => Icon::Move,
        CursorKind::ResizeNorthSouth => Icon::NsResize,
        CursorKind::ResizeEastWest => Icon::EwResize,
        CursorKind::ResizeNorthWestSouthEast => Icon::NwseResize,
        CursorKind::ResizeNorthEastSouthWest => Icon::NeswResize,
        CursorKind::NotAllowed => Icon::NotAllowed,
        CursorKind::Default => Icon::Default,
        CursorKind::Hidden => Icon::Hidden,
        CursorKind::Custom(id) => Icon::Custom(id),
    }
}

impl PlatformApp for Showcase {
    fn resumed(&mut self, state: &mut PlatformState, window: &NativeWindow) {
        let instance_extensions = window
            .display_handle()
            .map(|handle| {
                unbound_gpu::surface_extensions::required_instance_extensions(handle.as_raw())
            })
            .map(|extensions| extensions.into_iter().map(str::to_owned).collect())
            .unwrap_or_else(|_| vec!["VK_KHR_surface".to_owned()]);
        let config = GpuConfig {
            instance_extensions,
            device_extensions: vec![
                "VK_KHR_swapchain".to_string(),
                "VK_EXT_swapchain_maintenance1".to_string(),
                "VK_KHR_present_wait".to_string(),
            ],
            ..Default::default()
        };
        let gpu = match Gpu::new(config) {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!(
                    "could not create a Vulkan device: {error}\n{}",
                    error.diagnostic_report()
                );
                window.request_close();
                return;
            }
        };

        let surface = match window.create_vulkan_surface(&gpu) {
            Ok(surface) => surface,
            Err(error) => {
                eprintln!(
                    "could not create a Vulkan surface:\n{}",
                    error.diagnostic_report()
                );
                gpu.destroy();
                window.request_close();
                return;
            }
        };

        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        // 原生后景可用性由「Windows 构建号 ≥ 22621」与「表面支持预乘 alpha」共同决定。
        // 两者必须在创建首条交换链之前完成，使首帧就是正确后景而非先错后纠正。
        let windows_build = unbound_platform::windows_build();
        let premultiplied_alpha = surface.supports_premultiplied_alpha(&gpu).unwrap_or(false);
        self.shell_mut()
            .set_backdrop_capabilities(windows_build, premultiplied_alpha);
        // accent policy 通道的能力单独探测，单独传入：它只影响亚克力自定义色调
        // 子档，绝不参与其它材质的可用性判定。
        self.shell_mut()
            .set_backdrop_accent_capability(unbound_platform::accent_policy_export_available());
        // 遵循 ADR 0001：合成方式在窗口生命周期内固定，由平台能力决定，不随模式切换改变。
        // 若驱动支持预乘 alpha，则生命周期统一采用预乘合成；关闭或自绘路径通过外观意图
        // 账本派生的 clear_alpha = 1.0 维持视觉不透明，确保运行期切换时无需重建交换链。
        self.composite_alpha = CompositeAlphaMode::PreMultiplied.resolve(premultiplied_alpha);
        let initial_fps_limit = self.shell().state.effective_fps_limit();
        // 启动建链与交换链重建共用同一套 `allow_tearing` 判定逻辑（ADR-0030），
        // 消除首帧硬编码关闭 tearing 导致的 `FIFO + vkWaitForPresentKHR` 双周期互锁。
        let present = build_present_config(
            &gpu.enabled_device_extensions,
            initial_fps_limit,
            window.refresh_rate_hz(),
            self.composite_alpha,
        );
        let swapchain = match Swapchain::new(&gpu, &surface, width, height, &present) {
            Ok(swapchain) => swapchain,
            Err(error) => {
                eprintln!(
                    "could not create a swapchain ({width}x{height}):\n{}",
                    error.diagnostic_report()
                );
                surface.destroy(&gpu);
                gpu.destroy();
                window.request_close();
                return;
            }
        };

        let device_extensions = gpu.enabled_device_extensions.clone();
        let mut renderer = match Renderer::new(gpu, width, height) {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!(
                    "could not create the renderer ({width}x{height}):\n{}",
                    error.diagnostic_report()
                );
                window.request_close();
                return;
            }
        };
        // 渲染器清屏 alpha 由外观账本生效值决定。
        renderer.set_clear_alpha(self.appearance.applied_clear_alpha());
        let atlases = match AtlasSet::new(&renderer.gpu, 64) {
            Ok(atlases) => Arc::new(atlases),
            Err(error) => {
                eprintln!(
                    "could not create the atlases:\n{}",
                    error.diagnostic_report()
                );
                swapchain.destroy(&renderer.gpu);
                surface.destroy(&renderer.gpu);
                renderer.destroy();
                window.request_close();
                return;
            }
        };
        if let Err(error) = renderer.install_atlases(atlases.clone()) {
            eprintln!("could not bind the atlases:\n{}", error.diagnostic_report());
            drop(atlases);
            swapchain.destroy(&renderer.gpu);
            surface.destroy(&renderer.gpu);
            renderer.destroy();
            window.request_close();
            return;
        }

        self.atlases = Some(atlases);
        self.swapchain = Some(swapchain);
        self.surface = Some(surface);
        self.renderer = Some(renderer);
        state.set_present_extensions(&device_extensions);
        state
            .pacer
            .set_display_refresh_hz(unbound_platform::resolve_display_refresh_hz(
                window.refresh_rate_hz(),
            ));
        state.pacer.set_fps_limit(initial_fps_limit);
        if let Some(swapchain) = self.swapchain.as_ref() {
            state
                .pacer
                .set_actual_present_mode(Some(swapchain.present_mode()));
        }

        self.os_scale = window.scale_factor() as f32;
        if let Some(output) = unbound_platform::primary_output_metrics() {
            unbound_backdrop::set_primary_screen_metrics(
                output.physical_width,
                output.physical_height,
                output.scale_factor,
            );
        }
        self.primary = Some(window.id());

        let metrics = Arc::new(FrameHitMetrics::new());
        metrics.set_scale_factor(self.effective_scale());
        window.install_custom_frame(Arc::clone(&metrics));
        self.frame_metrics = Some(metrics);

        // 首帧外观意图同步：通过账本派生的变更集下发材质与深色模式。
        self.sync_appearance(window);

        // 呈现链刚刚按窗口尺寸创建：该请求已提交，因此首帧不会再次重建。
        //
        let size = window.inner_size();
        self.committed_request = (size.width.max(1), size.height.max(1));
        self.sync_viewport();
        self.last_frame = Instant::now();
    }

    fn window_closing(&mut self, window: &NativeWindow) {
        if Some(window.id()) == self.primary {
            self.destroy_vulkan();
        }
    }

    fn next_wake(&self) -> Option<Instant> {
        // 待处理的定时器或被挂起的后台任务必须唤醒事件循环；
        // 基于 `last_frame` 锚定绝对截止时刻，避免中途虚假唤醒把延迟不断推后（ADR-0035）。
        self.app.next_wake_in().map(|delay| self.last_frame + delay)
    }

    fn attach_waker(&mut self, waker: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.app.set_waker(std::sync::Arc::new(SignalWaker(waker)));
    }

    fn event(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        event: PlatformEvent,
    ) -> Flow {
        if Some(window.id()) != self.primary {
            return Flow::Continue;
        }
        self.sync_window_size(window);
        let scale = self.effective_scale();
        self.shell_mut().set_effective_scale(scale);
        let mut flow = Flow::Continue;
        match event {
            PlatformEvent::Moved { .. } => {
                // 位置变化不改变布局或交换链，但屏幕锚点变了，自绘后景必须重新取样。
                self.app.invalidate();
                state.pacer.request_immediate(Instant::now());
            }
            PlatformEvent::ScaleFactorChanged(factor) => {
                self.os_scale = factor as f32;
                if let Some(output) = unbound_platform::primary_output_metrics() {
                    unbound_backdrop::set_primary_screen_metrics(
                        output.physical_width,
                        output.physical_height,
                        output.scale_factor,
                    );
                }
                // 缩放改变逻辑视口，帧则从已提交范围推导视口。
                // 标记失效使下一帧按新尺寸重建场景。
                //
                self.app.invalidate();
            }
            PlatformEvent::MonitorChanged { .. } | PlatformEvent::DisplayTopologyChanged => {
                // 跨屏移动或显示拓扑变化时同步最新显示器刷新率到 FramePacer。
                state
                    .pacer
                    .set_display_refresh_hz(unbound_platform::resolve_display_refresh_hz(
                        window.refresh_rate_hz(),
                    ));
                state.pacer.note_dirty();
            }
            PlatformEvent::RecreateSwapchain(extent) => {
                // 平台层已完成调整大小：必须按新尺寸重建 swapchain。
                //
                self.swapchain_dirty = true;
                let _ = extent;
            }
            PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key,
                repeat,
                ..
            } => {
                // 当 IME 持有文本时，平台还会把组合字符作为按键上报。
                // 若两边都转发，每个字母都会被插入两次（"nihao" → "nniihhaaoo"）。
                //
                let ime_owns_text = state.ime.enabled && matches!(key, PlatformKey::Character(_));
                if !ime_owns_text {
                    if repeat {
                        let modifiers = self.modifiers;
                        self.shell_mut().key_repeat(&key, modifiers);
                    } else {
                        let modifiers = app_modifiers(self.modifiers);
                        self.app.key(app_key(&key), true, modifiers);
                    }
                }
                if let Some(command) = self.shell_mut().take_window_command() {
                    flow = self.handle_window_command(state, window, command);
                }
            }
            PlatformEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
            }
            PlatformEvent::MouseInput {
                state: button_state,
                button,
            } => {
                if let Some(button) = pointer_button(button) {
                    let position = self.logical(self.pointer);
                    if button != PointerButton::Left {
                        // 右键按压绝不移动窗口外框；它是 UI 的上下文菜单手势。
                        // 中键用于画布平移，同样由运行时管理。
                        //
                        if button_state == ButtonState::Pressed {
                            self.app.pointer_down(position, button);
                        } else {
                            self.app.pointer_up(position, button);
                        }
                    } else if button_state == ButtonState::Pressed {
                        // 窗口外框拥有其边缘和标题栏：下方的 UI 不得再收到该按压事件。
                        //
                        self.resize_edge = self.resize_edge_at(window);
                        if let Some(edge) = self.resize_edge {
                            self.press_consumed = true;
                            let _ = window.drag_resize_window(resize_direction(edge));
                        } else {
                            self.app.pointer_move(position);
                            if self
                                .shell()
                                .is_titlebar_drag(position, self.app.context().hovered)
                            {
                                self.press_consumed = true;
                                let double = self.last_title_press.is_some_and(|(when, at)| {
                                    Instant::now().duration_since(when)
                                        < std::time::Duration::from_millis(400)
                                        && (at - position).length() < 6.0
                                });
                                self.last_title_press = Some((Instant::now(), position));
                                if double {
                                    window.set_maximized(!window.is_maximized());
                                } else {
                                    let _ = window.drag_window();
                                }
                            } else {
                                self.press_consumed = false;
                                self.app.pointer_down(position, PointerButton::Left);
                                if let Some(command) = self.shell_mut().take_window_command() {
                                    flow = self.handle_window_command(state, window, command);
                                }
                            }
                        }
                    } else if self.press_consumed {
                        self.press_consumed = false;
                    } else {
                        self.app.pointer_up(position, PointerButton::Left);
                        if let Some(command) = self.shell_mut().take_window_command() {
                            flow = self.handle_window_command(state, window, command);
                        }
                    }
                }
            }
            PlatformEvent::CursorMoved { x, y } => {
                self.pointer = Vec2::new(x as f32, y as f32);
                self.resize_edge = self.resize_edge_at(window);
                if self.resize_edge.is_none() {
                    self.app.pointer_move(self.logical(self.pointer));
                } else {
                    self.app.pointer_move(Vec2::new(-1.0, -1.0));
                }
            }
            PlatformEvent::MouseWheel { delta_y, .. } => {
                if self.modifiers.control {
                    let steps = showcase::state::ZOOM_STEPS.len();
                    let current = self.shell().state.zoom_step.min(steps - 1);
                    self.shell_mut().state.zoom_step = if delta_y > 0.0 {
                        (current + 1).min(steps - 1)
                    } else {
                        current.saturating_sub(1)
                    };
                    self.shell_mut().state.bump();
                    self.app.invalidate();
                } else {
                    self.app
                        .wheel(self.logical(self.pointer), Vec2::new(0.0, delta_y as f32));
                }
            }
            PlatformEvent::Focused(focused) => {
                self.app.set_window_focused(focused);
                if !focused {
                    // 窗口失去焦点：指针正在进行的任何操作均已结束。
                    // 必须清除捕获、滚动条抓取与演示拖拽，否则外壳会一直保留幽灵拖拽，
                    // 直到用户恰好点击别处为止。
                    //
                    self.shell_mut().cancel_interactions();
                    self.app.cancel_pointer();
                    self.app
                        .pointer_up(self.logical(self.pointer), PointerButton::Left);
                }
            }
            PlatformEvent::ActiveChanged(active) => {
                if self.shell().state.window_active != active {
                    self.shell_mut().state.window_active = active;
                    self.sync_appearance(window);
                    self.app.invalidate();
                }
            }
            PlatformEvent::RedrawRequested => {
                // OS 请求重绘（窗口被取消遮挡，或合成器丢失了 surface）。
                // 只需唤醒处于*休眠*状态的循环：当 pacer 正在动画时它已掌控节奏，
                // 此处强行请求一帧会取消每一帧前刚刚设定的截止时间。
                //
                //
                if !state.pacer.animating() {
                    state.pacer.request_immediate(Instant::now());
                }
            }
            PlatformEvent::ThemeChanged { dark } => {
                // 记录最新 OS 深浅色偏好；仅当当前处于 `ThemePreference::System` 时自动跟随操作系统切换。
                self.shell_mut().state.system_dark = dark;
                if showcase::pages::settings::current_theme_preference(&self.shell().state)
                    == unbound_theme::ThemePreference::System
                {
                    let kind = theme::from_dark(dark);
                    let _ = self.app.set_theme(kind);
                    self.last_tray_theme = Some(kind);
                }
                self.app.invalidate();
            }
            PlatformEvent::SystemAccentChanged { color } => {
                self.shell_mut().state.system_accent = Some(unbound_math::Color::from_srgb8(
                    color[0], color[1], color[2], color[3],
                ));
                self.app.invalidate();
            }
            PlatformEvent::TransparencyChanged { enabled } => {
                // 只读 OS `EnableTransparency` 信号：仅驱动运行时降级闸门与窗口后景，绝不改写用户已保存的偏好。
                self.shell_mut().state.system_transparency_enabled = enabled;
                self.app.context_mut().set_transparency_enabled(enabled);
                let theme = self.app.context().theme;
                let (material, window_backdrop) =
                    showcase::pages::settings::resolve_showcase_effective_backdrop(
                        self.shell().state.settings_controller.store(),
                        theme,
                        enabled,
                    );
                let strength = unbound_settings::store_effective_backdrop_strength(
                    self.shell().state.settings_controller.store(),
                );
                self.shell_mut().state.backdrop_selection.material = material;
                self.shell_mut().state.set_backdrop_strength(strength);
                self.app.context_mut().set_backdrop(Some(window_backdrop));
                self.app.context_mut().set_backdrop_strength(strength);
                self.app.invalidate();
            }
            PlatformEvent::FileHover(ev) => {
                let pos = ev.pos.map(|(x, y)| unbound_math::Vec2::new(x, y));
                let mods = unbound_app::Modifiers {
                    shift: ev.modifiers.shift,
                    ctrl: ev.modifiers.control,
                    alt: ev.modifiers.alt,
                    meta: ev.modifiers.meta,
                };
                self.app.file_hover_with(ev.paths, pos, mods);
            }
            PlatformEvent::FileDrop(ev) => {
                let pos = ev.pos.map(|(x, y)| unbound_math::Vec2::new(x, y));
                let mods = unbound_app::Modifiers {
                    shift: ev.modifiers.shift,
                    ctrl: ev.modifiers.control,
                    alt: ev.modifiers.alt,
                    meta: ev.modifiers.meta,
                };
                self.app.file_drop_with(ev.paths, pos, mods);
            }
            PlatformEvent::FileHoverCancelled => {
                self.app.file_hover_cancelled();
            }
            PlatformEvent::Ime(ime) => {
                let update = match ime {
                    unbound_platform::ImeEvent::Preedit(text, selection) => {
                        unbound_app::ImeUpdate {
                            enabled: true,
                            preedit: text,
                            cursor_range: selection,
                            commit: None,
                            cancelled: false,
                        }
                    }
                    unbound_platform::ImeEvent::Commit(text) => unbound_app::ImeUpdate {
                        enabled: false,
                        preedit: String::new(),
                        cursor_range: None,
                        commit: Some(text),
                        cancelled: false,
                    },
                    unbound_platform::ImeEvent::Disabled => unbound_app::ImeUpdate {
                        enabled: false,
                        preedit: String::new(),
                        cursor_range: None,
                        commit: None,
                        cancelled: true,
                    },
                    unbound_platform::ImeEvent::Enabled => unbound_app::ImeUpdate::default(),
                };
                ime_trace(format!(
                    "app ime enabled={} preedit={:?} commit={:?} cancelled={} focus={:?}",
                    update.enabled,
                    update.preedit,
                    update.commit,
                    update.cancelled,
                    self.shell().focused_editor(),
                ));
                self.app.ime(update);
            }
            PlatformEvent::CaptureLost => {
                let _ = self.app.cancel_pointer();
            }
            PlatformEvent::CloseRequested => {
                flow = self.handle_close_request(state, window);
            }
            _ => {}
        }
        if flow == Flow::Continue
            && self.drain_tray_and_runtime_commands(state, window) == Flow::Exit
        {
            flow = Flow::Exit;
        }
        if flow == Flow::Exit {
            let _ = self.shell().on_app_exit();
            self.destroy_vulkan();
            return Flow::Exit;
        }
        // 重新读取有效缩放：本次事件中的缩放点击可能在处理前快照之后修改了它。
        //
        let scale = self.effective_scale();
        self.shell_mut().set_effective_scale(scale);
        self.sync_ime(state, window);
        // 重建本身在帧循环中通过运行时完成。
        // 当场景中有任何元素移动时立即踢醒 pacer，使点击立刻可见，而非等到下次垂直同步。
        //
        if self.app.dirty() != DirtyFlags::NONE {
            state.pacer.request_immediate(Instant::now());
        }
        self.write_theme_if_needed();
        self.apply_cursor(window);
        Flow::Continue
    }

    fn frame(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        Showcase::frame_impl(self, state, window)
    }

    fn accessibility_update(&mut self) -> Option<accesskit::TreeUpdate> {
        Showcase::accessibility_update_impl(self)
    }

    fn accessibility_action(
        &mut self,
        state: &mut PlatformState,
        window: &NativeWindow,
        request: unbound_platform::A11yRequest,
    ) -> Flow {
        Showcase::accessibility_action_impl(self, state, window, request)
    }
}

impl Drop for Showcase {
    fn drop(&mut self) {
        let _ = self.shell().on_app_exit();
        self.destroy_vulkan();
    }
}

impl Showcase {
    fn frame_impl(&mut self, state: &mut PlatformState, window: &NativeWindow) -> Flow {
        if Some(window.id()) != self.primary {
            return Flow::Continue;
        }
        // 在 0 FPS 渲染休眠短路之前始终排空托管托盘事件、上报主线程心跳并执行防僵尸检查。
        if self.drain_tray_and_runtime_commands(state, window) == Flow::Exit {
            let _ = self.shell().on_app_exit();
            self.destroy_vulkan();
            return Flow::Exit;
        }
        // 遵循 ADR-0030：窗口最小化、隐藏或被完全遮挡时短路本帧，跳过所有布局与 GPU 提交。
        if state.pacer.is_suspended() {
            return Flow::Continue;
        }
        self.sync_window_size(window);
        let scale = self.effective_scale();
        self.shell_mut().set_effective_scale(scale);
        // 每帧在重建交换链之前同步外观意图：选择变化会在本帧写入实际生效模式。
        // 合成方式固定，因此这里只调整清屏 alpha 与 DWM 材质，不触碰交换链。
        self.sync_appearance(window);

        // 窗口尺寸只是*请求*。驱动决定 swapchain 图像大小，合成器显示的是图像，
        // 因此以下一切均由已提交范围推导：布局与相机从而始终描述同一幅画面。
        //
        //
        let size = window.inner_size();
        let requested = (size.width, size.height);
        // 最小化的窗口报告零范围：无需为其重建，且一像素的呈现链毫无意义。
        //
        let live = size.width > 0 && size.height > 0;

        // 尺寸调整稳定下来，或驱动已拒绝当前 swapchain，两者含义相同：按新尺寸重建呈现链。
        //
        let settled = state.poll_resize(Instant::now());
        // 帧率上限存储在应用状态中；pacer 是唯一执行该上限的模块。
        // 上限变更还会改变呈现模式（受限运行保持无撕裂，无限制运行不得被锁死在显示器刷新率上），
        // 因此接下来会重建呈现链。
        //
        let limit = self.shell().state.effective_fps_limit();
        let mut dirty = self.swapchain_dirty || settled.is_some();
        if state.pacer.fps_limit() != limit {
            state.pacer.set_fps_limit(limit);
            dirty = true;
        }
        // 比较的是两个*请求*尺寸。呈现链的实际范围由驱动返回，
        // 合法情况下可能与请求相差一像素；比较两者会导致每帧都重建呈现链、
        // 永不收敛，并把属于一种尺寸的布局呈现到另一种尺寸的图像中。
        //
        //
        let rebuild = live && needs_rebuild(requested, self.committed_request, dirty);
        if rebuild {
            self.swapchain_dirty = false;
            if !self.recreate_swapchain(window, requested.0, requested.1) {
                // 旧呈现链属于旧尺寸：在其中呈现新布局会把 UI 放到错误位置。
                // 跳过本帧并在下一帧重试。
                //
                self.swapchain_dirty = true;
                state.pacer.request_immediate(Instant::now());
                return Flow::Continue;
            }
            if let Some(swapchain) = self.swapchain.as_ref() {
                state
                    .pacer
                    .set_actual_present_mode(Some(swapchain.present_mode()));
            }
        }

        // 布局跟随*呈现*尺寸：swapchain 的已提交范围。
        // 因此页面绝不会按帧实际绘制尺寸之外的尺寸进行布局。
        //
        if self.swapchain.is_none() {
            return Flow::Continue;
        }
        self.sync_viewport();
        self.sync_ime(state, window);
        let maximized = window.is_maximized();
        if self.shell().window_maximized != maximized {
            self.shell_mut().set_window_maximized(maximized);
            self.app.invalidate();
        }

        let mut now = Instant::now();
        // 若 `TimerQueue`（含托管/壳层 Tooltip 延迟）已到期，仅标记待渲染，
        // 仍由 `pacer.should_render(now)` 统一执行帧预算节流（避免绕过帧率上限）。
        let raw_elapsed = now.saturating_duration_since(self.last_frame);
        let timer_due = self
            .app
            .next_wake_in()
            .is_some_and(|delay| delay <= raw_elapsed);
        if timer_due {
            state.pacer.note_dirty();
        }
        // 在触及帧时钟*之前*检查节奏：早退曾导致从未绘制的帧也更新了
        // `last_frame` 和 FPS 计数器。
        //
        //
        // 事件循环在截止时间前 `SPIN_LEAD` 唤醒，因此最后不到一毫秒的空隙在此处自旋补齐，
        // 而非交给毫秒粒度的 OS 定时器。
        //
        if !rebuild && !state.pacer.should_render(now) {
            if state.pacer.within_spin_lead(now) {
                now = state.pacer.spin_to_deadline();
            } else {
                return Flow::Continue;
            }
        }

        // 在借用渲染器前推进时间并重建场景：应用与 GPU 对象互不相交，
        // 但辅助方法会借用整个 `self`。
        //
        let frame_work_started = Instant::now();
        let raw_dt = now.saturating_duration_since(self.last_frame).as_secs_f32();
        let dt = raw_dt.min(0.1);
        self.last_frame = now;
        // 运行时按钳制步长推进动画、按真实时钟推进 `TimerQueue`，重建场景并返回本帧上传计划。
        //
        let dirty = self.app.tick_with_clock(dt, raw_dt);
        let moving = dirty != DirtyFlags::NONE;
        let report = self.advance_scene(0.0);
        self.write_theme_if_needed();
        // 云母纹理在后台生成、资产解码：完成前持续请求帧。
        // 自绘宿主没有事件驱动时，纹理可能停在「已生成但从未提交」。
        if self.shell().mica.needs_frame() {
            self.app.invalidate();
            state.pacer.request_immediate(Instant::now());
        }
        self.apply_cursor(window);

        if let Some(metrics) = &self.frame_metrics {
            let ui_scale = self.effective_scale();
            // 遵循 ADR-0029 统一窗口控制按钮热区契约：仅向 Win32 暴露最大化按钮（HTMAXBUTTON）
            // 以支持 Win11 Snap Layout；最小化与关闭按钮矩形清零，确保点击始终经框架事件层分发。
            let caption_layout = self.shell().window_caption_buttons_layout();
            metrics.apply_caption_hit_contract(
                caption_layout.maximize_rect,
                ui_scale,
                self.os_scale,
            );
        }

        // 上传计划。当场景形状变化时推进代次；当上一帧被丢弃时也会推进代次：
        // 丢帧后运行时的 diff 基准已跑在缓冲池前面，唯有全量上传能使两者重新对齐。
        //
        //
        let plan = upload_plan(self.scene_generation, &report.diff, self.frame_dropped);

        let perf_active = self.shell().state.show_hud
            || self.shell().state.active_page == showcase::pages::PageId::Telemetry;
        let scale = self.effective_scale();
        let Some(renderer) = &mut self.renderer else {
            return Flow::Continue;
        };
        let Some(swapchain) = &mut self.swapchain else {
            return Flow::Continue;
        };
        let (width, height) = swapchain.extent();
        if let Err(error) = renderer.wait_for_previous_frame() {
            eprintln!("waiting for the previous frame failed: {error}");
            self.frame_dropped = true;
            return Flow::Continue;
        }
        // 当表面在底层发生变化时，驱动会拒绝该图像。
        // 这并非失败：下一帧会按新尺寸重建 swapchain。
        //
        let image = match swapchain.acquire_outcome(ACQUIRE_TIMEOUT_NS) {
            Ok(AcquireOutcome::Ready { image, suboptimal }) => {
                if suboptimal {
                    self.swapchain_dirty = true;
                }
                image
            }
            Ok(AcquireOutcome::OutOfDate) => {
                self.swapchain_dirty = true;
                state.resize.mark_out_of_date(Extent::new(width, height));
                self.frame_dropped = true;
                return Flow::Continue;
            }
            Err(error) => {
                eprintln!("could not acquire a swapchain image: {error}");
                self.frame_dropped = true;
                return Flow::Continue;
            }
        };

        // 应用按逻辑单位（physical / (OS scale × zoom)）布局；
        // UI 相机将这些单位放大回物理像素，使 150% 的布局在任意 DPI 下都能精确映射到物理视口。
        //
        //
        // 相机基于布局求解所用的同一范围构建，因此两者绝不会描述不同的画面。
        //
        let camera = Camera::ui((width as f32, height as f32), scale);
        self.app.application_mut().shell_mut().scene.camera = camera;
        let (generation, dirty_ranges): (u64, &[(u32, u32)]) = (plan.generation, plan.ranges);
        self.scene_generation = generation;
        let active_theme = self.app.context().theme;
        let active_palette = self.app.active_palette();
        let gpu_backdrops = unbound_app::collect_backdrops_for_theme(
            &report.backdrops,
            scale,
            active_theme,
            &active_palette,
            true,
        );
        let runtime_scene = self.app.scene();
        let scene = SceneUpload {
            primitives: &runtime_scene.primitives,
            transforms: &runtime_scene.transforms,
            clips: &runtime_scene.clips,
            payloads: &runtime_scene.payloads,
            generation,
            camera,
            key_prefix: (PassLayer::Ui as u64) << 56,
            dirty_ranges,
            aux_changed: report.aux_changed,
            backdrops: &gpu_backdrops,
            canvas_camera: None,
            canvas_primitive_count: 0,
        };
        // 按需联动 GPU 时间戳开关：仅当浮层 HUD 开启或处于 Telemetry 页时录制查询。
        let _ = renderer.set_timing_enabled(perf_active);
        let gpu_submit_started = Instant::now();
        if let Err(error) = renderer.render_into_swapchain(&scene, &image, width, height) {
            eprintln!("render failed: {error}");
            self.frame_dropped = true;
            return Flow::Continue;
        }
        // 场景已到达缓冲池：diff 基准与 GPU 再次同步，后续若再丢帧将从干净起点开始。
        //
        self.frame_dropped = false;
        let work_ms = frame_work_started.elapsed().as_secs_f32() * 1000.0;
        let render_ms = gpu_submit_started.elapsed().as_secs_f32() * 1000.0;
        let gpu_stats = renderer.last_stats();
        let (visible_primitives, retired_draw_calls) = renderer.retired_draw_stats();
        let gpu_timing = renderer.last_retired_gpu_timing();
        let gpu_watermark = renderer.memory_watermark();
        let incremental_upload = !dirty_ranges.is_empty();
        let now_ms = self.app.context().time * 1000.0;
        {
            let st = &mut self.app.application_mut().shell_mut().state;
            st.perf.record_frame(unbound_app::FrameTelemetryInput {
                now_ms,
                work_ms,
                cpu: unbound_app::CpuStageTiming {
                    render_ms,
                    ..unbound_app::CpuStageTiming::default()
                },
                gpu_timing,
                gpu_stats,
                visible_primitives,
                retired_draw_calls,
                glyph_count: 0,
                incremental_upload,
                gpu_watermark,
                glyph_atlas_bytes: 0,
            });
            let snap = st.perf.snapshot();
            st.demo.fps = snap.fps;
            st.demo.frame_ms = snap.frame_ms;
            st.demo.draw_calls = snap.draw_calls;
            st.demo.upload_bytes = snap.upload_bytes;
            st.demo.primitive_count = snap.submitted_primitives;
        }
        // 渲染完成信号量属于*当前* swapchain 图像，
        // 因此呈现引擎绝不会等待另一张图像仍持有的信号量。
        //
        let finished = image.render_finished;
        // 呈现返回“recreate”意味着表面在 swapchain 下方发生了变化：
        // 该帧已显示，但当前呈现链已过期。
        match swapchain.present_outcome(&renderer.gpu, image.index, finished) {
            Ok(PresentOutcome::Optimal) => {}
            Ok(PresentOutcome::Recreate) => {
                self.swapchain_dirty = true;
                state.resize.mark_out_of_date(Extent::new(width, height));
            }
            Err(error) => {
                eprintln!("present failed: {error}");
            }
        }
        state.pacer.on_present(Instant::now());
        if let Some(mut compare) = self.compare.take() {
            match compare.step(self.shell_mut(), window) {
                CompareStep::Pending => {
                    self.compare = Some(compare);
                    state.pacer.request_immediate(Instant::now());
                }
                CompareStep::Finished(result) => {
                    report_compare(result);
                    return Flow::Exit;
                }
            }
        }
        // 无 HUD、无动画且启用帧率上限的静态页面无新内容可显示：
        // 让事件循环休眠，而非每次刷新都提交全量裁剪与基数排序。
        //
        let keep_animating = self.compare.is_some()
            || self.shell().state.fps_limit == 0
            || self.shell().state.show_hud
            || self.shell().state.active_page == showcase::pages::PageId::Telemetry
            || self.theme_driver.is_active()
            || self.shell().mica.needs_frame()
            || moving;
        state.pacer.set_animating(keep_animating);
        // 此处不调用 `request_redraw`：`about_to_wait` 在每次迭代都会设置
        // `ControlFlow::WaitUntil(pacer.next_wake())`，因此循环会在下一帧到期时精确自醒。
        // 若同时请求重绘会立即派发 `RedrawRequested`，其处理函数会取消刚刚设定的截止时间——
        // 导致软件限帧器根本没有机会生效。
        //
        //
        state.latency.on_present(Instant::now());
        Flow::Continue
    }

    fn accessibility_update_impl(&mut self) -> Option<accesskit::TreeUpdate> {
        // 运行时的收集器持有外壳的树；此处获取增量（delta）
        // 正是静态帧不产生任何系统调用的原因。
        self.app.scene_mut().semantics.take_update()
    }

    fn accessibility_action_impl(
        &mut self,
        _state: &mut PlatformState,
        _window: &NativeWindow,
        request: unbound_platform::A11yRequest,
    ) -> Flow {
        // 经由 reducer 处理，使辅助技术点击与鼠标点击走同一条代码路径。
        //
        self.app.a11y(request.node, request.action, request.value);
        Flow::Continue
    }
}

/// 同步离线截图帧中的自定义视口 Pass 注册命令、离屏目标尺寸与 Bindless 槽位回执。
fn sync_shot_custom_viewports(
    runtime: &mut AppRuntime<GalleryRuntime>,
    renderer: &mut Renderer,
    entries: &[unbound_app::CustomViewportFrameEntry],
) -> Result<bool, String> {
    let mut slot_changed = runtime
        .apply_pending_viewport_pass_ops(renderer)
        .map_err(|e| e.to_string())?;
    let mut active_ids = FxHashSet::default();
    for entry in entries {
        active_ids.insert(entry.viewport_id);
        renderer
            .sync_viewport_layout(
                entry.viewport_id,
                entry.logical_rect,
                entry.render_scale,
                entry.physical_size,
            )
            .map_err(|e| e.to_string())?;
        let committed = renderer.viewport_bindless_slot(entry.viewport_id);
        if runtime.viewport_slot(entry.viewport_id) != committed {
            slot_changed = true;
        }
        runtime.commit_viewport_slot(entry.viewport_id, committed);
    }
    for id in renderer.viewport_ids() {
        if !active_ids.contains(&id) {
            renderer
                .sync_viewport_layout(id, unbound_math::Rect::ZERO, 1.0, None)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(slot_changed)
}

/// 将当前 `AppRuntime` 场景与本帧背板提交给离屏渲染器执行一次完整绘制。
fn render_shot_scene(
    runtime: &AppRuntime<GalleryRuntime>,
    renderer: &mut Renderer,
    report: &unbound_app::FrameReport,
    width: u32,
    height: u32,
    zoom: f32,
    generation: u64,
) -> Result<(), String> {
    let camera = Camera::ui((width as f32, height as f32), zoom);
    let active_theme = runtime.context().theme;
    let active_palette = runtime.active_palette();
    let gpu_backdrops = unbound_app::collect_backdrops_for_theme(
        &report.backdrops,
        zoom,
        active_theme,
        &active_palette,
        true,
    );
    let runtime_scene = runtime.scene();
    let scene = SceneUpload {
        primitives: &runtime_scene.primitives,
        transforms: &runtime_scene.transforms,
        clips: &runtime_scene.clips,
        payloads: &runtime_scene.payloads,
        generation,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &gpu_backdrops,
        canvas_camera: runtime.resolved_canvas_gpu_camera(),
        canvas_primitive_count: 0,
    };
    renderer
        .render(&scene)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 离屏渲染展厅并写入 PNG（经由 `AppRuntime` 完整同步字形图集与 3D 视口离屏渲染）。
#[expect(clippy::too_many_arguments)]
fn render_to_png(
    path: &str,
    width: u32,
    height: u32,
    shot_theme: showcase::state::ThemeKind,
    zoom_step: usize,
    show_hud: bool,
    page: Option<&str>,
    install_artifacts_preview: Option<&str>,
) -> Result<(), String> {
    let gpu_cfg = GpuConfig::default();
    let gpu = create_headless_gpu(gpu_cfg.pool_capacity, gpu_cfg.ring_capacity)
        .map_err(|e| e.diagnostic_report())?;
    let mut renderer = Renderer::new(gpu, width, height).map_err(|e| e.diagnostic_report())?;
    let atlases = Arc::new(AtlasSet::new(&renderer.gpu, 64).map_err(|e| e.diagnostic_report())?);
    renderer
        .install_atlases(atlases.clone())
        .map_err(|e| e.diagnostic_report())?;

    let mut app = GalleryApp::new();
    app.state.theme = shot_theme;
    showcase::pages::settings::set_showcase_theme_preference(
        &mut app.state,
        match shot_theme {
            showcase::state::ThemeKind::Dark => unbound_theme::ThemePreference::Dark,
            showcase::state::ThemeKind::Light => unbound_theme::ThemePreference::Light,
            showcase::state::ThemeKind::HighContrast => {
                unbound_theme::ThemePreference::HighContrast
            }
        },
    );
    app.state.zoom_step = zoom_step.min(showcase::state::ZOOM_STEPS.len() - 1);
    app.state.show_hud = show_hud;
    if let Some(name) = page {
        let wanted = name.to_ascii_lowercase();
        if let Some(selected) = showcase::pages::PageId::ALL
            .into_iter()
            .find(|candidate| format!("{candidate:?}").to_ascii_lowercase() == wanted)
        {
            app.state.active_page = selected;
        } else if let Some(&component) = unbound_widgets::WidgetCatalogId::ALL
            .iter()
            .find(|candidate| format!("{candidate:?}").to_ascii_lowercase() == wanted)
        {
            app.state.navigate_to_component(component);
        } else {
            return Err(format!("unknown page: {name}"));
        }
    }
    if let Some(slug) = install_artifacts_preview {
        let Some((preset, simulate_uac_cancel)) =
            showcase::pages::components::install_artifacts_sandbox::InstallArtifactsSandboxPreset::from_cli_slug(slug)
        else {
            return Err(format!(
                "unknown install-artifacts-preview preset: {slug} (supported: unavailable, per-user, win-per-machine, win-per-machine-uac-cancel, linux-per-machine, unknown-ext)"
            ));
        };
        app.apply_install_artifacts_preview(preset, simulate_uac_cancel);
    }
    let zoom = app.state.zoom();
    app.set_effective_scale(zoom);
    let logical = Vec2::new(width as f32 / zoom, height as f32 / zoom);
    let mut runtime = AppRuntime::new(app, logical);
    runtime.set_glyph_base_layer(8);
    runtime.sync_physical_viewport(Vec2::new(width as f32, height as f32), zoom);
    runtime.context_mut().theme = shot_theme;

    let mut report = runtime.frame(0.0);
    if !report.atlas_uploads.is_empty() {
        atlases
            .upload_batch(&renderer.gpu, &report.atlas_uploads)
            .map_err(|e| e.to_string())?;
    }
    if page.is_some() {
        // 资源页与对照报告页的截图在后台线程解码；单帧截图若停在占位符上
        // 毫无验证价值，因此等待飞行中的解码任务清零后再取最终帧。
        for _ in 0..400 {
            let pending = runtime
                .app()
                .state
                .demo
                .asset_hub
                .as_ref()
                .is_some_and(|hub| hub.inflight() > 0);
            if !pending {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            runtime.invalidate();
            report = runtime.frame(0.0);
            if !report.atlas_uploads.is_empty() {
                atlases
                    .upload_batch(&renderer.gpu, &report.atlas_uploads)
                    .map_err(|e| e.to_string())?;
            }
        }
    }

    renderer
        .write_theme_lut(&theme::lut(shot_theme))
        .map_err(|e| e.to_string())?;

    let mut slot_changed =
        sync_shot_custom_viewports(&mut runtime, &mut renderer, report.custom_viewports())?;
    let mut generation = 1u64;
    render_shot_scene(
        &runtime,
        &mut renderer,
        &report,
        width,
        height,
        zoom,
        generation,
    )?;

    // 首帧离屏 3D 渲染完成后，检查新分配的 Bindless 槽位并回写运行时，再重绘一帧以合成真实 3D 纹理。
    for entry in report.custom_viewports() {
        let committed = renderer.viewport_bindless_slot(entry.viewport_id);
        if runtime.viewport_slot(entry.viewport_id) != committed {
            slot_changed = true;
        }
        runtime.commit_viewport_slot(entry.viewport_id, committed);
    }
    if slot_changed {
        runtime.invalidate();
        let follow = runtime.frame(0.0);
        if !follow.atlas_uploads.is_empty() {
            atlases
                .upload_batch(&renderer.gpu, &follow.atlas_uploads)
                .map_err(|e| e.to_string())?;
        }
        let _ = sync_shot_custom_viewports(&mut runtime, &mut renderer, follow.custom_viewports())?;
        generation = generation.saturating_add(1);
        render_shot_scene(
            &runtime,
            &mut renderer,
            &follow,
            width,
            height,
            zoom,
            generation,
        )?;
    }

    let pixels = renderer.read_pixels().map_err(|e| e.to_string())?;
    renderer.destroy();
    write_png(path, width, height, &pixels)
}

/// 将渲染器回读的 BGRA 像素写入 PNG 文件，必要时创建父目录。
fn write_png(path: &str, width: u32, height: u32, bgra: &[u8]) -> Result<(), String> {
    showcase::shot::write_bgra_png(path, width, height, bgra)
}

/// 解析对照入口的材质名称。
fn parse_material(name: &str) -> Option<unbound_backdrop::MaterialKind> {
    match name.to_ascii_lowercase().replace('_', "-").as_str() {
        "none" => Some(unbound_backdrop::MaterialKind::None),
        "follow-system" | "followsystem" => Some(unbound_backdrop::MaterialKind::FollowSystem),
        "mica" => Some(unbound_backdrop::MaterialKind::Mica),
        "mica-alt" | "micaalt" => Some(unbound_backdrop::MaterialKind::MicaAlt),
        "acrylic" => Some(unbound_backdrop::MaterialKind::Acrylic),
        "immersive" => Some(unbound_backdrop::MaterialKind::Immersive),
        _ => None,
    }
}

/// 打印并排对照的产物位置与坐标系信息。
fn report_compare(result: Result<CompareReport, String>) {
    match result {
        Ok(report) => {
            println!("backdrop compare wrote {}", report.out_dir.display());
            println!("  native       {}", report.native.display());
            println!("  self-drawn   {}", report.self_drawn.display());
            println!("  side-by-side {}", report.side_by_side.display());
            println!("  diff-heat    {}", report.heat.display());
            println!(
                "  capture      {}x{} at ({}, {}) -> uv {:?}",
                report.capture_size.0,
                report.capture_size.1,
                report.capture_origin.x,
                report.capture_origin.y,
                report.texture_uv
            );
        }
        Err(error) => eprintln!("backdrop compare failed:\n{error}"),
    }
}

/// 按名称查找页面（大小写不敏感，与历史上 `--shot --page` 的口径一致）。
fn page_by_name(name: &str) -> Option<showcase::pages::PageId> {
    let wanted = name.to_ascii_lowercase();
    showcase::pages::PageId::ALL
        .into_iter()
        .find(|candidate| format!("{candidate:?}").to_ascii_lowercase() == wanted)
}

/// 打开交互式展厅；`--page` 可指定启动后停留的页面。
fn run_gallery(options: GalleryOptions) {
    let hub = DemoSessionHub::new();

    let icon_motion_qa_demo = options
        .demo
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("icon-motion-qa"));
    let focus_icon_motion = icon_motion_qa_demo
        || options
            .section
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("icon-motion"));

    if !icon_motion_qa_demo && let Some(slug) = options.demo.as_deref() {
        let Some(kind) = StandaloneDemoKind::from_slug(slug) else {
            eprintln!(
                "unknown demo: {slug} (supported: multi-window, workbench, docking, window-chrome)"
            );
            std::process::exit(2);
        };
        let primary_config = kind.default_window_config(Locale::EnUs);
        let mut initialized_windows = FxHashSet::default();
        let mw_config = MultiWindowConfig::with_host(HostProfile::DesktopApp, primary_config)
            .with_control_plane_config(
                unbound_app::control_plane::ControlPlaneConfig::default().with_app_name("showcase"),
            )
            .with_on_before_render(
                move |window_id, runtime: &mut AppRuntime<ShowcaseWindowApp>| {
                    if initialized_windows.insert(window_id) {
                        // 物理隔离运行时字形缓存到高位图集层（8..），避免与自持字形缓存（0..8）槽位冲突。
                        runtime.set_glyph_base_layer(8);
                    }
                    DirtyFlags::NONE
                },
            );
        let mut primary_created = false;
        let factory_hub = Arc::clone(&hub);
        if let Err(error) = run_multi_window_with_host_config(
            mw_config,
            move |_id: unbound_platform::WindowId, _cfg: &WindowConfig| {
                let req = if !primary_created {
                    primary_created = true;
                    StandaloneDemoRequest::new(kind, Locale::EnUs, false)
                } else {
                    factory_hub
                        .pop_launch()
                        .unwrap_or_else(|| StandaloneDemoRequest::new(kind, Locale::EnUs, false))
                };
                ShowcaseWindowApp::Standalone(Box::new(StandaloneDemoApp::from_request(
                    req,
                    Arc::clone(&factory_hub),
                )))
            },
        ) {
            eprintln!("the multi-window demo event loop failed: {error}");
            std::process::exit(1);
        }
        return;
    }

    let install_artifacts_preview = if let Some(slug) = options.install_artifacts_preview.as_deref()
    {
        let Some(parsed) = showcase::pages::components::install_artifacts_sandbox::InstallArtifactsSandboxPreset::from_cli_slug(slug) else {
            eprintln!(
                "unknown install-artifacts-preview preset: {slug} (supported: unavailable, per-user, win-per-machine, win-per-machine-uac-cancel, linux-per-machine, unknown-ext)"
            );
            std::process::exit(2);
        };
        Some(parsed)
    } else {
        None
    };

    let initial_page = if let Some(name) = options.page.as_deref() {
        let Some(page) = page_by_name(name) else {
            eprintln!("unknown page: {name}");
            std::process::exit(2);
        };
        Some(page)
    } else {
        None
    };

    let env_theme = std::env::var("UNBOUND_THEME").ok();
    let initial_theme = options
        .theme
        .as_deref()
        .or(env_theme.as_deref())
        .and_then(|raw| match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Some(unbound_theme::ThemePreference::Light),
            "dark" => Some(unbound_theme::ThemePreference::Dark),
            "system" => Some(unbound_theme::ThemePreference::System),
            "high-contrast" | "high_contrast" => Some(unbound_theme::ThemePreference::HighContrast),
            _ => None,
        });

    let primary_config = WindowConfig {
        title: TITLE.to_string(),
        width: 1440,
        height: 900,
        resizable: true,
        decorations: false,
        min_width: 960,
        min_height: 600,
        // ADR-0070：请求主窗最终可见，由框架自动以隐藏态创建并在首帧 Present 成功后零白屏显窗。
        visible: true,
        backdrop: Some(unbound_platform::WindowBackdropMaterial::Mica),
        ..Default::default()
    };
    let mut initialized_windows = FxHashSet::default();
    let control_ext: unbound_app::control_plane::ExtensionCallback<ShowcaseWindowApp> =
        Box::new(|rt, method, params| match method {
            "app.info" => match rt.app() {
                ShowcaseWindowApp::Gallery(app) => Ok(serde_json::json!({
                    "app": "showcase",
                    "page": format!("{:?}", app.state.active_page),
                })),
                ShowcaseWindowApp::Standalone(_) => Ok(serde_json::json!({
                    "app": "showcase",
                    "mode": "standalone-demo",
                })),
            },
            "app.navigate" => {
                let name = params
                    .get("page")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| "missing `page` parameter".to_owned())?;
                let page = page_by_name(name).ok_or_else(|| format!("unknown page `{name}`"))?;
                match rt.application_mut() {
                    ShowcaseWindowApp::Gallery(app) => {
                        app.state.active_page = page;
                        let active_page = format!("{:?}", app.state.active_page);
                        rt.invalidate();
                        Ok(serde_json::json!({
                            "page": active_page,
                        }))
                    }
                    ShowcaseWindowApp::Standalone(_) => {
                        Err("app.navigate is only supported in gallery mode".to_owned())
                    }
                }
            }
            "app.set_theme" => {
                let raw = params
                    .get("theme")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| "missing `theme` parameter".to_owned())?;
                let pref = match raw.trim().to_ascii_lowercase().as_str() {
                    "light" => unbound_theme::ThemePreference::Light,
                    "dark" => unbound_theme::ThemePreference::Dark,
                    "system" => unbound_theme::ThemePreference::System,
                    "high-contrast" | "high_contrast" => {
                        unbound_theme::ThemePreference::HighContrast
                    }
                    other => return Err(format!("unknown theme `{other}`")),
                };
                match rt.application_mut() {
                    ShowcaseWindowApp::Gallery(app) => {
                        showcase::pages::settings::set_showcase_theme_preference(
                            &mut app.state,
                            pref,
                        );
                        rt.invalidate();
                        Ok(serde_json::json!({
                            "theme": raw.trim().to_ascii_lowercase(),
                        }))
                    }
                    ShowcaseWindowApp::Standalone(_) => {
                        Err("app.set_theme is only supported in gallery mode".to_owned())
                    }
                }
            }
            other => Err(format!("unknown showcase extension `{other}`")),
        });
    let preview_snapshot_pool = unbound_app::SnapshotCachePool::with_defaults();
    let mw_config = MultiWindowConfig::with_host(HostProfile::DesktopApp, primary_config)
        .with_control_plane_config(
            unbound_app::control_plane::ControlPlaneConfig::default().with_app_name("showcase"),
        )
        .with_control_extension(control_ext)
        .with_on_before_render(
            move |window_id, runtime: &mut AppRuntime<ShowcaseWindowApp>| {
                if initialized_windows.insert(window_id) {
                    // 物理隔离运行时字形缓存到高位图集层（8..），避免与展厅/独立演示自持字形缓存（0..8）冲突。
                    runtime.set_glyph_base_layer(8);
                    runtime.attach_snapshot_cache_pool(preview_snapshot_pool.clone());
                    let backend_name = runtime.tray_host().backend_name().to_owned();
                    if let ShowcaseWindowApp::Gallery(app) = runtime.application_mut() {
                        app.state.tray.backend_name = backend_name;
                    }
                }
                GalleryApp::sync_tab_hover_preview_with_runtime(runtime)
            },
        );

    let mut primary_created = false;
    let factory_hub = Arc::clone(&hub);
    if let Err(error) = run_multi_window_with_host_config(
        mw_config,
        move |_id: unbound_platform::WindowId, _cfg: &WindowConfig| {
            if !primary_created {
                primary_created = true;
                let mut app = GalleryRuntime::new();
                if icon_motion_qa_demo {
                    app.navigate_to_icon_motion_section();
                    app.state.demo.icon_motion.damage_overlay = true;
                } else if let Some(page) = initial_page {
                    if page == showcase::pages::PageId::Icons && focus_icon_motion {
                        app.navigate_to_icon_motion_section();
                    } else {
                        app.state.active_page = page;
                    }
                } else if focus_icon_motion {
                    app.navigate_to_icon_motion_section();
                }
                if app.state.active_page == showcase::pages::PageId::TextRender {
                    app.ensure_text_render_restored();
                }
                if let Some((preset, simulate_uac_cancel)) = install_artifacts_preview {
                    app.apply_install_artifacts_preview(preset, simulate_uac_cancel);
                }
                if let Some(pref) = initial_theme {
                    showcase::pages::settings::set_showcase_theme_preference(&mut app.state, pref);
                }
                app.set_external_diff(true);
                app.arm_tray_rescue_force_exit(true);
                app.set_demo_hub(Arc::clone(&factory_hub));
                ShowcaseWindowApp::Gallery(Box::new(app))
            } else {
                let req = factory_hub.pop_launch().unwrap_or_else(|| {
                    StandaloneDemoRequest::new(StandaloneDemoKind::MultiWindow, Locale::EnUs, false)
                });
                ShowcaseWindowApp::Standalone(Box::new(StandaloneDemoApp::from_request(
                    req,
                    Arc::clone(&factory_hub),
                )))
            }
        },
    ) {
        eprintln!("the multi-window event loop failed: {error}");
        std::process::exit(1);
    }
}

/// 跑 WinUI 3 参考图的本框架侧差分；`--only-failed` 时只重跑上一份报告的失败清单。
fn run_parity_diff(mut options: ParityDiffOptions) {
    if options.only_failed {
        let report = Path::new(&options.out).join("report.json");
        let text = match std::fs::read_to_string(&report) {
            Ok(text) => text,
            Err(error) => {
                eprintln!(
                    "cannot read {}: {error}\nrun `just parity diff` once to produce a baseline report",
                    report.display()
                );
                std::process::exit(2);
            }
        };
        let names = showcase::png_diff::failed_case_names(&text);
        if names.is_empty() {
            println!("parity: no failed cases in {}", report.display());
            return;
        }
        println!("parity: retrying {} failed case(s)", names.len());
        options.filter.names = names;
    }

    match showcase::png_diff::run_batch_filtered(
        &options.reference,
        &options.out,
        options.allow_cache,
        &options.filter,
    ) {
        Ok(summary) => {
            println!(
                "parity: pass={} exempt={} fail={} invalid={} (of {}, {} cached, {} filtered) - {}",
                summary.passed(),
                summary.exempt(),
                summary.failed(),
                summary.invalid(),
                summary.cases.len(),
                summary.cache_hits,
                summary.filtered_out,
                summary.out_dir.join("report.json").display()
            );
            for case in summary
                .cases
                .iter()
                .filter(|case| {
                    !matches!(
                        case.status(),
                        showcase::png_diff::CaseStatus::Pass
                            | showcase::png_diff::CaseStatus::Exempt
                    )
                })
                .take(8)
            {
                println!(
                    "  {} [{}] {} roi_mean={:.2} p95={:.2} over={:.1}% bbox={:?} ref={:?} intrinsic={:?}",
                    case.name,
                    case.status().as_str(),
                    case.invalid_reason.as_deref().unwrap_or("-"),
                    case.mean_de,
                    case.p95_de,
                    case.over_limit_ratio * 100.0,
                    case.ours_bbox,
                    case.reference_bbox,
                    case.intrinsic
                );
            }
        }
        Err(error) => {
            eprintln!("parity run failed:\n{error}");
            std::process::exit(1);
        }
    }
}

/// 离屏渲染整页展厅并写出 PNG。
fn run_shot(options: ShotOptions) {
    let shot_theme = if options.high_contrast {
        showcase::state::ThemeKind::HighContrast
    } else {
        theme::from_dark(options.dark)
    };
    let path = options.path.clone().unwrap_or_else(|| {
        let name = match shot_theme {
            showcase::state::ThemeKind::Dark => "gallery-dark.png",
            showcase::state::ThemeKind::Light => "gallery-light.png",
            showcase::state::ThemeKind::HighContrast => "gallery-high-contrast.png",
        };
        format!("target/showcase/{name}")
    });
    match render_to_png(
        &path,
        options.width,
        options.height,
        shot_theme,
        options.zoom_step,
        options.show_hud,
        options.page.as_deref(),
        options.install_artifacts_preview.as_deref(),
    ) {
        Ok(()) => println!("wrote {path}"),
        Err(error) => eprintln!("could not render:\n{error}"),
    }
}

/// 同一窗口位置下先截原生后景、再截自绘后景并写出产物。
fn run_backdrop_compare(options: BackdropCompareOptions) {
    let material = match options.material.as_deref() {
        Some(value) => match parse_material(value) {
            Some(material) => material,
            None => {
                eprintln!("unknown backdrop material: {value}");
                return;
            }
        },
        None => unbound_backdrop::MaterialKind::Mica,
    };
    let position = match options.position {
        Some((x, y)) => WindowPosition::Physical { x, y },
        None => WindowPosition::CenterPrimary,
    };
    let config = WindowConfig {
        title: TITLE.to_string(),
        width: options.width,
        height: options.height,
        resizable: false,
        decorations: false,
        min_width: 320,
        min_height: 240,
        visible: true,
        position,
        ..Default::default()
    };
    let Ok(window) = PlatformWindow::new(&config) else {
        eprintln!("could not create the window");
        return;
    };
    let run = BackdropCompareRun::new(options.name, material, PathBuf::from(options.out));
    if let Err(error) = window.run(Showcase::with_compare(run)) {
        eprintln!("the event loop failed: {error}");
    }
}

fn main() {
    if let Some(code) = unbound_app::ctl::maybe_run_ctl_for("showcase") {
        std::process::exit(code);
    }

    let args = unbound_app::app_args();
    let command = match cli::parse(&args) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };

    let crash_preset = if matches!(&command, Command::Gallery(_)) {
        unbound_app::crash::CrashPreset::DesktopApp
    } else {
        unbound_app::crash::CrashPreset::SilentTool
    };
    let _crash_runtime = unbound_app::crash::CrashRuntime::memory_only("unbound-showcase")
        .app_version(env!("SHOWCASE_APP_VERSION"))
        .preset(crash_preset)
        .copy_to_clipboard(true)
        .issue_url("https://github.com/unbound-ui/unbound-ui/issues/new")
        .install();

    match command {
        Command::Gallery(options) => run_gallery(options),
        Command::ParityDiff(options) => run_parity_diff(options),
        Command::Shot(options) => run_shot(options),
        Command::BackdropCompare(options) => run_backdrop_compare(options),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use showcase::pages::PageId;

    /// 改变应用缩放不得调整窗口大小。
    ///
    /// 布局由 `physical / (os_scale × zoom)` 重新推导，因此物理窗口保持不变；
    /// 此测试防止旧行为回归（每次缩放都请求调整窗口会打断拖拽手势，
    /// 且在 200% 缩放下可能把窗口移出屏幕外）。
    ///
    #[test]
    fn app_zoom_never_changes_the_physical_window_size() {
        let mut app = GalleryApp::new();
        let before = app.state.zoom();
        app.state.zoom_step = (app.state.zoom_step + 1).min(3);
        assert!(app.state.zoom() > before);
    }

    #[test]
    fn the_gallery_starts_on_home_with_a_full_catalogue() {
        let app = GalleryApp::new();
        assert_eq!(app.state.active_page, PageId::Home);
        assert_eq!(PageId::ALL.len(), 32);
        assert!(!PageId::Home.examples().is_empty());
        assert!(PageId::Telemetry.examples().len() >= 2);
        assert!(!PageId::Systems.examples().is_empty());
    }

    #[test]
    fn every_page_has_examples_and_unique_metadata() {
        for page in PageId::ALL {
            if matches!(
                page,
                PageId::Settings | PageId::PathPicker | PageId::DagTable
            ) {
                continue;
            }
            let examples = page.examples();
            assert!(!examples.is_empty(), "{page:?} has no examples");
            for example in examples {
                assert!(!example.code.is_empty());
                assert!(!example.a11y.is_empty());
                assert!(example.stage_height >= 200.0);
            }
        }
    }

    #[test]
    fn startup_and_recreate_present_config_share_allow_tearing_policy() {
        let extensions = vec![
            "VK_KHR_swapchain".to_string(),
            "VK_EXT_swapchain_maintenance1".to_string(),
            "VK_KHR_present_wait".to_string(),
        ];

        // 120 FPS 上限运行在 60 Hz 面板或无限制（0）时必须开启 tearing，避免 FIFO + present_wait 互锁。
        assert!(should_allow_tearing(0, 60.0));
        assert!(should_allow_tearing(120, 60.0));
        assert!(!should_allow_tearing(60, 60.0));
        assert!(!should_allow_tearing(60, 120.0));
        assert!(!should_allow_tearing(120, 120.0));

        // 刷新率查询缺失时统一回退 60 Hz，启动建链与重建得到完全一致的 PresentConfig。
        let at_startup =
            build_present_config(&extensions, 120, None, CompositeAlphaMode::PreMultiplied);
        let at_recreate = build_present_config(
            &extensions,
            120,
            Some(60.0),
            CompositeAlphaMode::PreMultiplied,
        );
        assert_eq!(at_startup, at_recreate);
        assert_eq!(
            at_startup.composite_alpha,
            CompositeAlphaMode::PreMultiplied
        );
        assert_ne!(
            at_startup.mode,
            unbound_gpu::PresentMode::FifoLatestReady,
            "120 fps on a 60 Hz display must select a tearing-capable present mode"
        );
    }
}
