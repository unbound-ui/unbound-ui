//! lang-allow: 中文注释与文档
//! 应用上下文（`AppContext`）核心状态容器与域能力句柄入口。

mod assets;
mod focus;
mod form;
pub mod handles;
mod motion;
mod overlay;
mod scroll;
mod window;

pub use handles::{
    AssetsHandle, FocusHandle, FocusHandleMut, FormHandle, MotionHandle, MotionHandleMut,
    OverlayHandle, ScrollHandle, ScrollHandleMut,
};
pub(crate) use window::millis;

use crate::AppEvent;
use crate::AppKey;
use crate::CaptureRequest;
use crate::DataDragRequest;
use crate::EdgeAutoScrollLease;
use crate::ItemReorderDragRequest;
use crate::LogicalViewportArea;
use crate::MarqueeDragRequest;
use crate::Modifiers;
use crate::ScrollCommand;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::ViewportPassOp;
use crate::WindowClosePolicy;
use crate::WindowCommand;
use crate::canvas_camera::CanvasCamera2D;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::date_time::DateTimeFormatSettings;
use crate::date_time::ResolvedDateTimeFormat;
use crate::date_time::SystemDateTimeFormat;
use crate::i18n::I18nBundle;
use crate::multi_window::WindowGeometry;
use crate::scheduler::TimerRequest;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::tray::ManagedTrayHost;
use crossbeam_channel::Sender;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use unbound_anim::MotionPolicy;
use unbound_devtools::DevToolsLayoutSnapshot;
use unbound_devtools::DevToolsPolicy;
use unbound_gpu::ViewportId;
use unbound_input::CursorKind;
use unbound_input::{FocusCause, FocusId, FocusVisualPolicy, ScopeId};
use crate::scale_osd;
use unbound_input::TextInputMode;
use unbound_platform::ClipboardProvider;
use unbound_platform::WindowBackdropMaterial;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_theme::LoadingFeedbackPolicy;
use unbound_theme::ThemeKind;
use unbound_widgets::PerformanceMonitorCorner;
use unbound_widgets::PerformanceSnapshot;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::DragGuardConfig;
use unbound_workspace::GlobalDragState;

pub struct AppContext {
    /// 当前视口尺寸。
    pub viewport: Vec2,
    /// 当前激活主题。
    pub theme: ThemeKind,
    /// 是否跟随操作系统明暗设置。
    ///
    /// `false` 时窗口运行器不再把 `ThemeChanged` 事件套用到应用上——应用自己管主题，
    /// 系统换肤不应该偷偷覆盖用户的选择（启动器的「主题跟随系统」开关就依赖这个位）。
    pub follow_system_theme: bool,
    /// 当前只读性能快照（由运行时每帧同步，下游只读消费）。
    pub(crate) performance_snapshot: PerformanceSnapshot,
    /// 当前生效或最近请求的帧率节拍与呈现同步配置。
    pub(crate) frame_pacing_config: unbound_platform::FramePacingConfig,
    /// 应用通过 [`Self::set_frame_pacing_config`] 排队等待运行器同步的帧率节拍配置变更。
    pub(crate) pending_frame_pacing_config: Option<unbound_platform::FramePacingConfig>,
    /// 应用通过 [`Self::notify_interactive`] 排队的主动交互低延迟声明标志。
    pub(crate) pending_interactive_notify: bool,
    /// 当前窗口只读帧率节拍遥测快照（由运行器每帧同步，下游只读消费）。
    pub(crate) frame_pacing_telemetry: unbound_platform::FramePacingTelemetry,
    /// Read-only frame headroom and blur quality tier recommendation snapshot synced by the runner.
    pub(crate) frame_headroom: unbound_platform::FrameHeadroomSnapshot,
    /// 待同步回运行时的自定义性能指标变更队列。
    pub(crate) pending_custom_metrics: Vec<(String, String, Option<String>)>,
    /// 是否请求清空自定义性能指标。
    pub(crate) pending_clear_custom_metrics: bool,
    /// 待同步回运行时的托管浮层显隐覆写。
    pub(crate) pending_perf_visible: Option<bool>,
    /// 当前托管浮层可见性镜像（只读查询）。
    pub(crate) perf_monitor_visible: bool,
    /// 待同步回运行时的托管浮层停靠角覆写。
    pub(crate) pending_perf_corner: Option<PerformanceMonitorCorner>,
    /// 待同步回运行时的托管浮层鼠标穿透覆写。
    pub(crate) pending_perf_click_through: Option<bool>,
    /// 待同步回运行时的托管热键覆写（`Some(None)` 表示禁用热键）。
    pub(crate) pending_perf_hotkey: Option<Option<AppKey>>,
    /// 当前 UI DevTools 是否处于开启状态（只读镜像，每帧由运行时同步）。
    pub devtools_open: bool,
    /// 当前生效的 UI DevTools 策略（只读镜像，每帧由运行时同步）。
    pub devtools_policy: unbound_devtools::DevToolsPolicy,
    /// 待同步回运行时的 UI DevTools 策略覆写。
    pub(crate) pending_devtools_policy: Option<unbound_devtools::DevToolsPolicy>,
    /// 当前生效的宿主右键菜单截图策略（只读镜像，每帧由运行时同步）。
    pub context_menu_screenshot_policy: ContextMenuScreenshotPolicy,
    /// 待同步回运行时的宿主右键菜单截图策略覆写。
    pub(crate) pending_context_menu_screenshot_policy: Option<ContextMenuScreenshotPolicy>,
    /// 待同步回运行时的 UI DevTools 开关切换请求。
    pub(crate) pending_devtools_toggle: bool,
    /// 待同步回运行时的 UI DevTools Pick 模式切换请求。
    pub(crate) pending_devtools_pick: bool,
    /// 待同步回运行时的 UI DevTools 坐标直达检查请求。
    pub(crate) pending_devtools_inspect_at: Option<Vec2>,
    /// 当前 DevTools 布局与诊断叠层快照（只读镜像，每帧由运行时同步）。
    pub(crate) devtools_layout_snapshot: unbound_devtools::DevToolsLayoutSnapshot,
    /// 待同步回运行时的 DevTools 布局快照覆写。
    pub(crate) pending_devtools_layout_snapshot: Option<unbound_devtools::DevToolsLayoutSnapshot>,
    /// 当前宿主产品主题风格预设（如 `ProductPreset::RenderWorkbench`）。
    pub preset: unbound_theme::ProductPreset,
    /// 当前 OKLCH 品牌强调色预设（共 10 套）。
    pub accent: unbound_theme::AccentBrand,
    /// 可选操作系统主题强调色覆盖（显式覆盖色，优先于系统跟随色）。
    pub system_accent: Option<unbound_math::Color>,
    /// 操作系统最新强调色内存快照（由 OS 事件实时刷新，热路径零注册表/IPC 轮询）。
    pub os_system_accent: Option<unbound_math::Color>,
    /// 操作系统最新深色模式内存快照（由 OS `ThemeChanged` 事件实时刷新）。
    pub os_dark_mode: bool,
    /// 操作系统最新透明效果开关内存快照（由 OS `TransparencyChanged` 事件实时刷新）。
    pub os_transparency_enabled: bool,
    /// 是否跟随操作系统强调色（与显式覆盖 `system_accent` 解耦，默认开启）。
    pub follow_system_accent: bool,
    /// 全局动效治理策略（默认同步平台 `prefers_reduced_motion()`，支持宿主与无头测试覆写）。
    pub motion_policy: unbound_anim::MotionPolicy,
    /// 全局加载占位防闪烁策略（默认 `250ms` 延迟 + `200ms` 最短停留，支持宿主与无头测试覆写）。
    pub loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy,
    /// 框架级主题过渡配置（默认 240ms ease-out，设为 `0` 关闭过渡）。
    pub theme_transition: unbound_theme::ThemeTransitionConfig,
    /// 当前进行中的前景主题过渡剩余时长（秒，由运行器逐帧同步，供自绘后景叠化继承）。
    pub theme_transition_remaining_secs: f32,
    /// 当前原生窗口是否处于最大化状态（由窗口运行器自动同步）。
    pub window_maximized: bool,
    /// 当前原生窗口是否处于激活聚焦状态（由窗口运行器自动同步）。
    pub window_focused: bool,
    /// 当前顶层原生窗口是否处于激活态（与客户区键盘焦点解耦；嵌入式子窗口让渡焦点时仍为 `true`）。
    pub window_active: bool,
    /// 当前原生窗口是否处于最小化状态（由窗口运行器自动同步）。
    pub window_minimized: bool,
    /// 当前原生窗口是否处于可见状态（由窗口运行器自动同步）。
    pub window_visible: bool,
    /// Whether the current native window is pinned above other windows (synced by the runner).
    pub window_always_on_top: bool,
    /// 当前窗口生效或最近请求的后景材质意图（供应用在 `init`/`reduce` 中查询）。
    pub(crate) window_backdrop: Option<WindowBackdropMaterial>,
    /// 应用通过 [`Self::set_backdrop`] 排队等待运行时同步至外观意图账本的材质变更。
    pub(crate) pending_backdrop: Option<Option<WindowBackdropMaterial>>,
    /// 当前窗口生效或最近请求的后景效果强度（`0.0..=1.0`，默认 `1.0`）。
    pub(crate) backdrop_strength: f32,
    /// 应用通过 [`Self::set_backdrop_strength`] 排队等待运行时同步的后景效果强度变更。
    pub(crate) pending_backdrop_strength: Option<f32>,
    /// 当前原生窗口的系统后景材质（如 Mica / Acrylic）是否实际激活（由窗口运行器自动同步）。
    pub backdrop_active: bool,
    /// 全局透明效果开关（默认 `true`；只读系统透明策略闸门，关闭时全部表面无损回退纯色底板且不改写 `surface_style`）。
    pub transparency_enabled: bool,
    /// 全局表面材质风格（默认 [`unbound_theme::SurfaceStyle::Acrylic`]，ADR-0085）。
    pub surface_style: unbound_theme::SurfaceStyle,
    /// 全局圆角系统偏好设置（曲率预设、全局半径尺度与自定义超椭圆指数）。
    pub corner_settings: unbound_theme::CornerSettings,
    /// 全局外框与焦点几何度量配置（主宽度、外扩贴合间距，ADR-0125）。
    pub(crate) outline_settings: unbound_theme::OutlineSettings,
    /// 全局工作区标签页宽度策略设置（自适应范围或固定宽度）。
    pub tab_sizing: unbound_theme::TabSizingSettings,
    /// 应用通过 [`Self::set_corner_settings`] 或 [`Self::set_corner_preference`] 排队的原生窗口圆角偏好变更。
    pub(crate) pending_corner_preference: Option<unbound_platform::WindowCornerPreference>,
    /// 本帧主标题栏的实际逻辑高度（每帧根据主标题栏绑定自动刷新，未注册时为 `0.0`）。
    pub active_title_bar_height: f32,
    /// 本帧主标题栏窗口控制按钮组的实际逻辑宽度（来源于 `WindowCaptionButtons::total_width()`，未注册或无可见三键时为 `0.0`）。
    pub active_caption_buttons_width: f32,
    /// 当前原生窗口是否处于系统级真全屏状态（由窗口运行器自动同步）。
    pub window_fullscreen: bool,
    /// 当前原生窗口是否被完全遮挡或虚拟桌面隐藏（由窗口运行器自动同步）。
    pub window_occluded: bool,
    /// 当前窗口后端是否支持客户端显式指定全局屏幕坐标定位（Win32/X11 为 `true`，Wayland 为 `false`）。
    pub supports_global_window_positioning: bool,
    /// 操作系统物理显示 DPI 缩放比（第 1 层缩放，默认 `1.0`）。
    pub os_scale: f32,
    /// 全局 7 档 UI 逻辑缩放因子（第 2 层缩放，默认 `1.0`，范围 `0.75..=2.0`）。
    pub ui_scale: f32,
    /// 当前渲染表面物理像素尺寸基准（用于缩放档位或 DPI 变更时同步推导逻辑 `viewport`）。
    pub(crate) physical_viewport: Vec2,
    /// 缩放 OSD 浮层剩余显示秒数（与运行时托管的 `ScaleOsd` 倒计时与淡出动画保持同步）。
    pub scale_osd_remaining: f32,
    /// 运行时托管的界面缩放浮层配置、状态机与透明度动效控制器（ADR-0081）。
    pub(crate) scale_osd: scale_osd::ManagedScaleOsd,
    /// 应用内建的国际化资源包与当前语言区域（默认 `en-US`）。
    pub i18n: Rc<RefCell<I18nBundle>>,
    /// 用户日期与时间格式四维设置（区域策略、日期样式、时钟制式、秒数显示）。
    pub(crate) date_time_format_settings: DateTimeFormatSettings,
    /// 操作系统原生日期与时间格式快照（由启动探测与 `"intl"` 热刷新维护）。
    pub(crate) system_date_time_format: SystemDateTimeFormat,
    /// 结合用户设置、应用语种与系统快照解析后的当前生效日期时间格式。
    pub(crate) resolved_date_time_format: ResolvedDateTimeFormat,
    /// 东亚文字显式绑定的系统字体族（`None` 表示按文本内容自动判定）。
    ///
    /// 界面语言切换时必须同步：简中 / 繁中 / 日文 / 韩文的汉字字形各不相同，
    /// 用错字体族会让繁体界面出现简体字、日文界面出现简体字形。
    pub cjk_family: Option<&'static str>,
    /// 可选全局界面字体族覆盖（`None` 表示使用平台默认无衬线界面字体）。
    pub ui_font_family: Option<String>,
    /// 可选全局等宽字体族覆盖（`None` 表示使用平台默认等宽字体）。
    pub mono_font_family: Option<String>,
    /// 全局文字字号缩放因子（默认 `1.0`，范围 `0.75..=2.0`）。
    pub font_scale: f32,
    /// 当前聚焦节点（只读镜像，由 [`AppRuntime::sync_focus_context`] 从 [`FocusManager`] 单向同步）。
    pub(crate) focused_id: Option<FocusId>,
    /// 当前是否处于键盘焦点环可见态。
    pub(crate) focus_visual_active: bool,
    /// 当前窗口的焦点环视觉策略。
    pub(crate) focus_visual_policy: FocusVisualPolicy,
    /// 应用通过 [`Self::set_focus_visual_policy`] 排队的焦点视觉策略变更。
    pub(crate) pending_focus_visual_policy: Option<FocusVisualPolicy>,
    /// 框架级左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    pub(crate) single_click_cooldown_ms: u32,
    /// 应用通过 [`Self::set_single_click_cooldown_ms`] 排队的左键单击误触冷却变更。
    pub(crate) pending_single_click_cooldown_ms: Option<u32>,
    /// 框架级防误触拖拽守卫配置。
    pub(crate) drag_guard_config: unbound_workspace::DragGuardConfig,
    /// 应用通过 [`Self::set_drag_guard_config`] 排队的防误触拖拽守卫配置变更。
    pub(crate) pending_drag_guard_config: Option<unbound_workspace::DragGuardConfig>,
    /// 当前聚焦节点在 [`FocusTree`] 中由内向外的祖先作用域链。
    pub(crate) focused_scope_ancestors: Vec<ScopeId>,
    /// 当前聚焦节点声明的文本编辑与 IME 模式。
    pub(crate) focused_text_input_mode: TextInputMode,
    /// 指针下方的最顶层直接命中节点。
    pub hovered: Option<u64>,
    /// 因声明式祖先悬停冒泡而同步进入悬停态的同层祖先节点列表（不含顶层 `hovered` 自身）。
    pub hovered_ancestors: Vec<u64>,
    /// 当前按下的节点。
    pub pressed: Option<u64>,
    /// 因声明式祖先交互冒泡而同步进入按下态的同层祖先节点列表（不含顶层 `pressed` 自身，严格尊重 `STOP_POINTER_BUBBLE` 边界）。
    pub pressed_ancestors: Vec<u64>,
    /// 请求的光标样式。
    pub cursor: CursorKind,
    /// 上一次指针位置。
    pub pointer: Vec2,
    /// 当前实时键盘修饰键状态（由运行时在每次派发事件前与 `set_modifiers` 时同步）。
    pub modifiers: Modifiers,
    /// 自运行时启动以来的秒数。
    pub time: f64,
    /// 请求运行时在本次归约后聚焦某个节点。
    pub request_focus: Option<(u64, FocusCause)>,
    /// 请求运行时在本次归约后失焦。
    pub request_blur: bool,
    /// 请求运行时在本次归约后执行一次 `F6` / `Shift+F6` 地标焦点环切（`Some(backwards)`）。
    pub pending_landmark_cycle: Option<bool>,
    /// 请求运行时在本次归约后清除当前指针捕获/拖拽状态。
    pub(crate) request_cancel_drag: bool,
    /// 请求运行时在本次归约后受控接管或释放指针捕获。
    pub(crate) request_capture: Option<CaptureRequest>,
    /// 当前活跃的边缘自动滚动租约快照。
    pub(crate) edge_autoscroll: Option<EdgeAutoScrollLease>,
    /// 本次回调期间请求的边缘自动滚动租约变更（`Some(lease)` 表示更新或清除）。
    pub(crate) edge_autoscroll_request: Option<Option<EdgeAutoScrollLease>>,
    /// 当前进程级拖拽会话仲裁器状态快照。
    pub(crate) active_drag_kind: ActiveDragKind,
    /// 单一事实源的全局拖拽只读状态快照（与 [`AppRuntime::global_drag_state`] 同步）。
    pub(crate) global_drag_state: GlobalDragState,
    /// 本次回调期间请求的框选拖拽锁变更。
    pub(crate) marquee_drag_request: Option<MarqueeDragRequest>,
    /// 本次回调期间请求的可重排卡片拖拽锁变更。
    pub(crate) item_reorder_drag_request: Option<ItemReorderDragRequest>,
    /// 本次回调期间请求的应用内数据拖拽生命周期操作队列。
    pub(crate) data_drag_requests: Vec<DataDragRequest>,
    /// 最近一次拖拽投放（外部或应用内）是否已被框架内置控件（如 `PathPicker`）消费，供宿主防止底层容器重复处理。
    pub(crate) last_drag_consumed_by_widget: bool,
    /// 请求运行时在下次布局求解后将指定节点自动滚入安全视口（`BringIntoView`）。
    pub request_bring_into_view: Option<u64>,
    /// 局部状态池，与渲染它的视图共享。
    pub(crate) widget_state: Rc<RefCell<WidgetStateStore>>,
    /// 本次归约期间请求的定时器，由运行时排空。
    pub(crate) timer_requests: Vec<TimerRequest>,
    /// 本次归约期间取消的定时器，由运行时排空。
    pub(crate) timer_cancels: Vec<TimerToken>,
    /// 与运行时队列共享，确保两侧 token 唯一。
    pub(crate) timer_tokens: Rc<Cell<u64>>,
    /// 后台任务投递结果的目标通道。
    pub(crate) async_sender: Option<Sender<AppEvent>>,
    /// 后台任务投递结果时唤醒休眠的事件循环（与 [`AppRuntime`] 共享延迟绑定槽位）。
    pub(crate) waker: SharedAppWaker,
    /// 上一个处理器消费了多少当前滚轮增量。
    pub(crate) scroll_consumed: Vec2,
    /// 冒泡派发过程中当前正在接收事件的逻辑节点键。
    pub(crate) event_target: Option<u64>,
    /// 当前正在处理的键盘事件是否为操作系统长按自动连发重复键。
    pub(crate) key_repeat: bool,
    /// 共享剪贴板提供者（窗口模式为 SystemClipboard，无头模式为 MemoryClipboard）。
    pub(crate) clipboard: Rc<RefCell<Box<dyn ClipboardProvider>>>,
    /// 运行期请求应用的文本渲染设置变更（若为 Some 则在每帧开始前生效）。
    pub text_settings: Option<unbound_text::TextRenderSettings>,
    /// 当前活跃的 2D 画布世界相机（`None` 时仅使用标准 `Camera::ui`）。
    pub canvas_camera: Option<CanvasCamera2D>,
    /// 应用在 `reduce` 中排入的待执行窗口控制命令队列。
    pub(crate) pending_window_commands: Vec<WindowCommand>,
    /// 各标签栏待消费的关闭请求（左键点击 `×` 或中键点击可关闭标签页）。
    pub(crate) tab_close_requests: Rc<RefCell<FxHashMap<u64, TabHitTarget>>>,
    /// 各标签栏待消费的新建按钮（`+`）点击请求。
    pub(crate) tab_add_requests: Rc<RefCell<FxHashSet<u64>>>,
    /// 各标签栏待消费的 `+ | v` 右侧下拉菜单按钮点击请求（保存下拉按钮锚点矩形）。
    pub(crate) tab_add_dropdown_requests: Rc<RefCell<FxHashMap<u64, Rect>>>,
    /// 各标签栏待消费的扩展 `TabStripAction::IconButton` 点击请求（保存动作 ID 与锚点矩形）。
    pub(crate) tab_action_requests: Rc<RefCell<FxHashMap<u64, (u64, Rect)>>>,
    /// 各标签栏最近一次右键命中的具体标签目标（索引与 ID）。
    pub(crate) tab_context_targets: Rc<RefCell<FxHashMap<u64, TabHitTarget>>>,
    /// 各上下文菜单待消费的最近一次左键点击激活项路径（按 `ViewBuilder::context_menu` 的 `key` 索引）。
    pub(crate) context_menu_activated: Rc<RefCell<FxHashMap<u64, Vec<usize>>>>,
    /// 最近一帧已注册的可滚动区域快照（供 `is_scrollbar_hovered` / `scrollbar_*_rect` 查询）。
    pub(crate) scroll_areas: Rc<RefCell<Vec<unbound_widgets::ScrollableArea>>>,
    /// 最近一帧已注册的虚拟视口逻辑滚动区域快照。
    pub(crate) logical_viewports: Rc<RefCell<Vec<LogicalViewportArea>>>,
    /// Platform identifier of the host window owning this runtime.
    pub(crate) window_id: unbound_platform::WindowId,
    /// 宿主窗口在屏幕物理坐标系中的外框矩形。
    pub(crate) window_outer_bounds: unbound_platform::ScreenRect,
    /// 宿主窗口在非最大化普通状态下的外框矩形（供最大化退出后持久化恢复）。
    pub(crate) window_normal_bounds: Option<unbound_platform::ScreenRect>,
    /// 原生顶层窗口句柄（仅 Windows 下同步填入 `HWND`，非 Windows 为 `None`）。
    pub(crate) native_hwnd: Option<isize>,
    /// 当前窗口所在显示器句柄标识（仅 Windows 下同步填入 `HMONITOR`，非 Windows 为 `None`）。
    pub(crate) monitor_id: Option<u64>,
    pub(crate) ime_preedit_active: bool,
    /// Snapshot of physical screen geometries for all registered windows in this process.
    pub(crate) all_window_geometries: Arc<Vec<WindowGeometry>>,
    /// 当前运行期缓存的多显示器物理工作区与 DPI 缩放快照。
    pub(crate) monitor_work_areas: Arc<Vec<unbound_platform::MonitorWorkArea>>,
    /// 当前窗口是否显式允许作为跨窗停靠拖拽的落点目标（默认 `true`）。
    pub(crate) dock_drop_enabled: bool,
    /// 待由运行时统一执行的程序化滚动指令队列（ADR-0056）。
    pub(crate) scroll_commands: Vec<ScrollCommand>,
    /// 与运行时共享的托管系统托盘宿主（供 `init` / `reduce` 直接挂载与更新托盘）。
    pub(crate) tray_host: Rc<RefCell<ManagedTrayHost>>,
    /// 声明式窗口关闭策略（默认 `ExitOnLastWindow`，与既有应用保持兼容）。
    pub(crate) window_close_policy: WindowClosePolicy,
    /// 当前帧位于活跃浮层子树内的节点键快照（供 `is_node_in_overlay` 只读查询）。
    pub(crate) overlay_nodes: Rc<RefCell<FxHashSet<u64>>>,
    /// 当前帧活跃浮层的视口矩形快照（供 `is_point_in_overlay` 只读查询）。
    pub(crate) overlay_rects: Rc<RefCell<Vec<Rect>>>,
    /// 当前帧已挂载的内置交互控件及其子热区归属键快照（供 `is_mounted_widget` 只读查询）。
    pub(crate) mounted_widget_keys: Rc<RefCell<FxHashSet<u64>>>,
    /// 上一帧布局树具名节点父键映射快照（含子热区归属，跨 `PORTAL` 截断，供 `is_hovered_in_subtree` O(depth) 回溯）。
    pub(crate) layout_parent_keys: Rc<RefCell<FxHashMap<u64, u64>>>,
    /// 上一帧布局树具名节点的视口矩形快照（供 `widget_rect` 只读查询）。
    pub(crate) layout_widget_rects: Rc<RefCell<FxHashMap<u64, Rect>>>,
    /// 当前快捷键作用域是否为 `"TextInput"`（由 `AppRuntime::set_key_context` 同步）。
    pub(crate) text_input_key_context: bool,
    /// 当前正在分发的事件是否已被框架内置挂载控件消费（仅在 `reduce` 回调期间有效）。
    pub(crate) widget_consumed: bool,
    /// 应用层是否在当前事件回调中显式调用了 [`Self::stop_pointer_propagation`]。
    pub(crate) pointer_propagation_stopped: bool,
    /// 已提交的自定义 GPU 视口 Bindless 纹理槽位镜像（由运行时同步，供应用只读查询）。
    pub(crate) custom_viewport_slots: FxHashMap<unbound_gpu::ViewportId, u32>,
    /// 应用通过 [`AppContext`] 排队等待运行时同步的自定义 GPU 视口渲染倍率覆写队列。
    pub(crate) pending_viewport_render_scales: Vec<(unbound_gpu::ViewportId, f32)>,
    /// 应用通过 [`AppContext`] 排队等待运行时执行的自定义视口 Pass 注册与注销队列。
    pub(crate) pending_viewport_pass_ops: Vec<ViewportPassOp>,
    /// 应用通过 [`Self::invalidate`] 或 [`Self::set_theme`] 标记的待消费重绘请求标志。
    pub(crate) pending_dirty: Cell<bool>,
    /// 应用通过 [`Self::request_animation_frame`] 在只读绘制期间发起的动画保活请求标志。
    pub(crate) animation_requested: Cell<bool>,
}

impl core::fmt::Debug for AppContext {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("AppContext")
            .field("viewport", &self.viewport)
            .field("theme", &self.theme)
            .field("focused_id", &self.focused_id)
            .field("focus_visual_active", &self.focus_visual_active)
            .field("focused_text_input_mode", &self.focused_text_input_mode)
            .field("hovered", &self.hovered)
            .field("hovered_ancestors", &self.hovered_ancestors)
            .field("pressed", &self.pressed)
            .field("pressed_ancestors", &self.pressed_ancestors)
            .field("cursor", &self.cursor)
            .field("pointer", &self.pointer)
            .field("modifiers", &self.modifiers)
            .field("time", &self.time)
            .field("widget_state", &self.widget_state)
            .finish_non_exhaustive()
    }
}


impl AppContext {
    /// 获取焦点域只读能力句柄。
    #[inline]
    #[must_use]
    pub fn focus(&self) -> FocusHandle<'_> {
        FocusHandle::new(self)
    }

    /// 获取焦点域可变能力句柄。
    #[inline]
    pub fn focus_mut(&mut self) -> FocusHandleMut<'_> {
        FocusHandleMut::new(self)
    }

    /// 获取滚动域只读能力句柄。
    #[inline]
    #[must_use]
    pub fn scroll(&self) -> ScrollHandle<'_> {
        ScrollHandle::new(self)
    }

    /// 获取滚动域可变能力句柄。
    #[inline]
    pub fn scroll_mut(&mut self) -> ScrollHandleMut<'_> {
        ScrollHandleMut::new(self)
    }

    /// 获取浮层域只读能力句柄。
    #[inline]
    #[must_use]
    pub fn overlay(&self) -> OverlayHandle<'_> {
        OverlayHandle::new(self)
    }

    /// 获取资产与媒体域能力句柄。
    #[inline]
    #[must_use]
    pub fn assets(&self) -> AssetsHandle<'_> {
        AssetsHandle::new(self)
    }

    /// 获取表单与日期时间格式化域能力句柄。
    #[inline]
    #[must_use]
    pub fn form(&self) -> FormHandle<'_> {
        FormHandle::new(self)
    }

    /// 获取动效域只读能力句柄。
    #[inline]
    #[must_use]
    pub fn motion(&self) -> MotionHandle<'_> {
        MotionHandle::new(self)
    }

    /// 获取动效域可变能力句柄。
    #[inline]
    pub fn motion_mut(&mut self) -> MotionHandleMut<'_> {
        MotionHandleMut::new(self)
    }
}
