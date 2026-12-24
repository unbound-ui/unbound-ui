//! 跨平台 WebView 宿主核心值类型、能力声明与事件定义。

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::capture_policy::CaptureReadbackPolicy;
use crate::error::WebViewError;
use crate::validation::MAX_VIEWPORT_DIMENSION;

/// 宿主产生事件、状态迁跃或新离屏帧时触发的零耦合唤醒回调。
///
/// 调用方可传入帧节拍器唤醒闭包（如 `move || wake_handle.wake()`），
/// 保持 `unbound-webview` 对应用循环 crate 零依赖。
pub type WebViewWakeCallback = Arc<dyn Fn() + Send + Sync>;

/// WebView 渲染模式。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewRenderMode {
    /// 离屏纹理合成模式：由引擎画布统一合成，避免子窗口 Airspace 遮挡。
    #[default]
    EmbeddedTexture,
    /// 原生子窗口直显模式：用于 DRM 播放、极限帧率或驱动兼容兜底。
    ChildWindow,
}

impl WebViewRenderMode {
    /// 返回与当前模式相反的目标模式，便于双向热切。
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::EmbeddedTexture => Self::ChildWindow,
            Self::ChildWindow => Self::EmbeddedTexture,
        }
    }
}

impl fmt::Display for WebViewRenderMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmbeddedTexture => f.write_str("embedded_texture"),
            Self::ChildWindow => f.write_str("child_window"),
        }
    }
}

/// 宿主声明式能力集合。
///
/// 上层应用应据此决定界面呈现与降级路径，而非对平台名称做硬编码判断。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WebViewCapabilities {
    /// 是否支持离屏纹理合成模式（`EmbeddedTexture`）。
    pub supports_embedded_texture: bool,
    /// 是否支持原生子窗口直显模式（`ChildWindow`）。
    pub supports_child_window: bool,
    /// 是否支持双模式零重载实时热切。
    pub supports_live_hotswap: bool,
    /// 是否支持后台休眠挂起（`TrySuspend`）。
    pub supports_suspend: bool,
}

impl WebViewCapabilities {
    /// 返回全部能力均为 `false` 的空能力集合。
    #[must_use]
    pub const fn none() -> Self {
        Self {
            supports_embedded_texture: false,
            supports_child_window: false,
            supports_live_hotswap: false,
            supports_suspend: false,
        }
    }

    /// 返回双模式、热切与休眠均受支持的完整能力集合。
    #[must_use]
    pub const fn full() -> Self {
        Self {
            supports_embedded_texture: true,
            supports_child_window: true,
            supports_live_hotswap: true,
            supports_suspend: true,
        }
    }

    /// 检查宿主是否支持指定的渲染模式。
    #[must_use]
    pub const fn supports_mode(&self, mode: WebViewRenderMode) -> bool {
        match mode {
            WebViewRenderMode::EmbeddedTexture => self.supports_embedded_texture,
            WebViewRenderMode::ChildWindow => self.supports_child_window,
        }
    }
}

/// WebView 运行时可用性探测结果。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WebViewRuntimeAvailability {
    /// 运行时已就绪，附带探测到的浏览器内核版本字符串。
    Ready {
        /// 探测到的 WebView 运行时版本号。
        browser_version: String,
    },
    /// 当前平台支持 WebView 宿主，但缺少必需的系统运行时（如 Evergreen WebView2 Runtime）。
    MissingRuntime,
    /// 当前操作系统平台暂不支持真实 WebView 宿主后端。
    UnsupportedPlatform,
}

impl WebViewRuntimeAvailability {
    /// 返回运行时是否已就绪。
    #[must_use]
    pub const fn is_ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    /// 若运行时已就绪，返回其版本字符串。
    #[must_use]
    pub fn browser_version(&self) -> Option<&str> {
        match self {
            Self::Ready { browser_version } => Some(browser_version.as_str()),
            Self::MissingRuntime | Self::UnsupportedPlatform => None,
        }
    }
}

/// WebView 视口几何规格（物理像素契约）。
///
/// # 物理像素与缩放契约
/// - `width` 与 `height` 统一使用**物理像素**，直接作用于 WGC 捕获帧池、
///   WinRT `ContainerVisual::SetSize`、`ICoreWebView2Controller::SetBounds`
///   及原生子窗口几何尺寸；
/// - `scale_factor` 经 `ICoreWebView2Controller3::SetRasterizationScale` 控制 CSS 逻辑缩放，
///   满足 `logical = physical / scale_factor`；
/// - 调用方由逻辑布局矩形换算时，必须乘以 `scale_factor` 并钳制为 `>= 1` 物理像素
///   （可直接调用 [`Self::from_logical`]）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WebViewViewport {
    /// 视口宽度（物理像素，必须大于 0）。
    pub width: u32,
    /// 视口高度（物理像素，必须大于 0）。
    pub height: u32,
    /// DPI 缩放因子（必须为有限正数，用于控制 CSS 逻辑缩放比例）。
    pub scale_factor: f32,
}

impl WebViewViewport {
    /// 以物理像素宽高与 DPI 缩放因子构造视口规格。
    #[must_use]
    pub const fn new(width: u32, height: u32, scale_factor: f32) -> Self {
        Self {
            width,
            height,
            scale_factor,
        }
    }

    /// 由逻辑尺寸与 DPI 缩放因子换算构造物理像素视口规格。
    ///
    /// 按 `physical = round(logical * scale_factor)` 换算，并将物理宽高钳制为 `>= 1`；
    /// 若 `scale_factor` 非有限正数，则原样保留以便调用方通过 [`Self::is_valid`] 检出非法参数。
    #[must_use]
    pub fn from_logical(logical_width: f32, logical_height: f32, scale_factor: f32) -> Self {
        let effective_scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let to_physical = |logical: f32| -> u32 {
            if !logical.is_finite() || logical <= 0.0 {
                1
            } else {
                let px = (f64::from(logical) * f64::from(effective_scale)).round();
                px.clamp(1.0, f64::from(u32::MAX)) as u32
            }
        };
        Self {
            width: to_physical(logical_width),
            height: to_physical(logical_height),
            scale_factor,
        }
    }

    /// 校验物理像素视口尺寸与缩放因子是否合法（含单边上限与 RGBA8 字节乘法防溢出检查）。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= MAX_VIEWPORT_DIMENSION
            && self.height <= MAX_VIEWPORT_DIMENSION
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .is_some()
            && self.scale_factor.is_finite()
            && self.scale_factor > 0.0
    }
}

impl Default for WebViewViewport {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            scale_factor: 1.0,
        }
    }
}

/// 虚拟主机目录映射的跨源资源访问策略（对齐 `COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND`）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewHostResourceAccessKind {
    /// 拒绝跨源访问。
    Deny,
    /// 允许跨源访问（适合本地 HTML 加载同目录 CSS、图片或脚本资源）。
    #[default]
    Allow,
    /// 仅拒绝 CORS 请求。
    DenyCors,
}

/// 创建 WebView 宿主实例时的初始化参数。
#[derive(Clone)]
pub struct WebViewCreateOptions {
    /// 可选初始导航 URL。
    pub initial_url: Option<String>,
    /// 初始渲染模式（默认 `EmbeddedTexture`）。
    pub initial_mode: WebViewRenderMode,
    /// 初始视口尺寸与缩放因子。
    pub viewport: WebViewViewport,
    /// 是否强制以隐私模式（`InPrivate`）启动；为 `true` 时严禁向常规 Profile 落盘。
    pub is_private: bool,
    /// 非隐私模式下使用的受控 Profile 目录；隐私模式下将被忽略。
    pub profile_dir: Option<PathBuf>,
    /// 是否默认静音启动（默认 `true`，避免快速预览时突兀发声）。
    pub default_muted: bool,
    /// 离屏捕获 RGBA8 回读策略（默认保障 `take_latest_frame()` 稳定产出有效帧）。
    pub capture_readback_policy: CaptureReadbackPolicy,
    /// 可选零耦合唤醒回调；事件、状态迁跃或新离屏帧到达时触发。
    pub on_wake: Option<WebViewWakeCallback>,
}

impl fmt::Debug for WebViewCreateOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebViewCreateOptions")
            .field("initial_url", &self.initial_url)
            .field("initial_mode", &self.initial_mode)
            .field("viewport", &self.viewport)
            .field("is_private", &self.is_private)
            .field("profile_dir", &self.profile_dir)
            .field("default_muted", &self.default_muted)
            .field("capture_readback_policy", &self.capture_readback_policy)
            .field("on_wake", &self.on_wake.as_ref().map(|_| "<callback>"))
            .finish()
    }
}

impl PartialEq for WebViewCreateOptions {
    fn eq(&self, other: &Self) -> bool {
        self.initial_url == other.initial_url
            && self.initial_mode == other.initial_mode
            && self.viewport == other.viewport
            && self.is_private == other.is_private
            && self.profile_dir == other.profile_dir
            && self.default_muted == other.default_muted
            && self.capture_readback_policy == other.capture_readback_policy
            && self.on_wake.is_some() == other.on_wake.is_some()
    }
}

impl Default for WebViewCreateOptions {
    fn default() -> Self {
        Self {
            initial_url: None,
            initial_mode: WebViewRenderMode::EmbeddedTexture,
            viewport: WebViewViewport::default(),
            is_private: false,
            profile_dir: None,
            default_muted: true,
            capture_readback_policy: CaptureReadbackPolicy::AlwaysRgba8,
            on_wake: None,
        }
    }
}

impl WebViewCreateOptions {
    /// 设置初始导航 URL。
    #[must_use]
    pub fn with_initial_url(mut self, url: impl Into<String>) -> Self {
        self.initial_url = Some(url.into());
        self
    }

    /// 设置初始渲染模式。
    #[must_use]
    pub const fn with_initial_mode(mut self, mode: WebViewRenderMode) -> Self {
        self.initial_mode = mode;
        self
    }

    /// 设置初始视口规格。
    #[must_use]
    pub const fn with_viewport(mut self, viewport: WebViewViewport) -> Self {
        self.viewport = viewport;
        self
    }

    /// 设置隐私模式标记（`InPrivate`）。
    #[must_use]
    pub const fn with_private(mut self, is_private: bool) -> Self {
        self.is_private = is_private;
        self
    }

    /// 设置常规模式下的受控 Profile 目录。
    #[must_use]
    pub fn with_profile_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.profile_dir = Some(dir.into());
        self
    }

    /// 设置是否默认静音启动。
    #[must_use]
    pub const fn with_default_muted(mut self, muted: bool) -> Self {
        self.default_muted = muted;
        self
    }

    /// 设置离屏捕获 RGBA8 回读策略。
    #[must_use]
    pub const fn with_capture_readback_policy(mut self, policy: CaptureReadbackPolicy) -> Self {
        self.capture_readback_policy = policy;
        self
    }

    /// 设置事件与新帧唤醒回调。
    #[must_use]
    pub fn with_on_wake<F>(mut self, on_wake: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.on_wake = Some(Arc::new(on_wake));
        self
    }
}

/// WebView 宿主生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewLifecycleState {
    /// 宿主正在异步创建底层环境与控制器；期间的控制命令会入队并在就绪后按序冲刷。
    Creating,
    /// 正常运行，可响应导航、输入与帧捕获。
    Active,
    /// 已通过 `TrySuspend` 进入休眠挂起态，暂停离屏抓帧以释放资源。
    Suspended,
    /// 连续发生达到阈值的进程崩溃，已进入熔断终态，等待上层切换静态降级卡片。
    CircuitBroken,
    /// 宿主已显式关闭销毁。
    Closed,
}

/// 鼠标按键枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewMouseButton {
    /// 鼠标左键。
    Left,
    /// 鼠标右键。
    Right,
    /// 鼠标中键。
    Middle,
    /// 侧键 1（通常为后退）。
    XButton1,
    /// 侧键 2（通常为前进）。
    XButton2,
}

/// 鼠标与键盘事件附带的修饰键状态。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WebViewModifiers {
    /// Shift 键是否按下。
    pub shift: bool,
    /// Ctrl 键是否按下。
    pub ctrl: bool,
    /// Alt 键是否按下。
    pub alt: bool,
    /// Meta / Win / Command 键是否按下。
    pub meta: bool,
}

/// 转发给离屏 WebView 的鼠标与滚轮输入事件。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WebViewMouseEvent {
    /// 光标移动。
    Move {
        /// 相对 WebView 视口左上角的 X 坐标。
        x: f32,
        /// 相对 WebView 视口左上角的 Y 坐标。
        y: f32,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
    /// 鼠标按键按下。
    ButtonDown {
        /// 按下的按键。
        button: WebViewMouseButton,
        /// 相对视口左上角的 X 坐标。
        x: f32,
        /// 相对视口左上角的 Y 坐标。
        y: f32,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
    /// 鼠标按键抬起。
    ButtonUp {
        /// 抬起的按键。
        button: WebViewMouseButton,
        /// 相对视口左上角的 X 坐标。
        x: f32,
        /// 相对视口左上角的 Y 坐标。
        y: f32,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
    /// 鼠标滚轮滚动。
    Wheel {
        /// 水平滚动增量。
        delta_x: f32,
        /// 垂直滚动增量。
        delta_y: f32,
        /// 光标 X 坐标。
        x: f32,
        /// 光标 Y 坐标。
        y: f32,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
    /// 光标离开 WebView 视口区域。
    Leave,
}

/// 转发给离屏 WebView 的键盘输入事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebViewKeyEvent {
    /// 按键按下。
    KeyDown {
        /// 平台虚拟键码（Windows 对应 `VK_*`）。
        virtual_key: u16,
        /// 可选硬件扫描码。
        scan_code: u16,
        /// 是否为长按自动重复事件。
        is_repeat: bool,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
    /// 按键抬起。
    KeyUp {
        /// 平台虚拟键码（Windows 对应 `VK_*`）。
        virtual_key: u16,
        /// 可选硬件扫描码。
        scan_code: u16,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
    /// 文本字符输入（对应 `WM_CHAR` 或 IME 字符提交）。
    Char {
        /// 输入的 Unicode 字符。
        character: char,
        /// 修饰键状态。
        modifiers: WebViewModifiers,
    },
}

/// 离屏捕获产出的 RGBA8 纹理帧。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewFrame {
    /// 帧宽度（像素）。
    pub width: u32,
    /// 帧高度（像素）。
    pub height: u32,
    /// 单调递增的帧代次编号。
    pub generation: u64,
    /// 紧凑排列的 RGBA8 像素数据（长度为 `width * height * 4`）。
    pub pixels_rgba8: Vec<u8>,
}

impl WebViewFrame {
    /// 计算期望的 RGBA8 字节长度。
    #[must_use]
    pub const fn expected_byte_len(&self) -> usize {
        (self.width as usize)
            .saturating_mul(self.height as usize)
            .saturating_mul(4)
    }

    /// 校验帧尺寸与像素缓冲区长度是否一致且非空（使用防溢出乘法避免超大尺寸误判）。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .is_some_and(|expected| self.pixels_rgba8.len() == expected)
    }
}

/// `CapturePreview` 产出的 PNG 静态截屏数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewPreviewPng {
    /// 截屏宽度（像素）。
    pub width: u32,
    /// 截屏高度（像素）。
    pub height: u32,
    /// 完整的 PNG 编码字节流。
    pub bytes: Vec<u8>,
}

impl WebViewPreviewPng {
    /// 标准 8 字节 PNG 文件头魔数。
    pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

    /// 校验字节流是否带有合法 PNG 文件头签名。
    #[must_use]
    pub fn has_png_signature(&self) -> bool {
        self.bytes.starts_with(&Self::PNG_SIGNATURE)
    }
}

/// WebView 子进程异常失败分类（对齐 `ProcessFailed` 契约）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessFailureKind {
    /// 浏览器主进程意外退出。
    BrowserProcessExited,
    /// 渲染进程意外退出。
    RenderProcessExited,
    /// 渲染进程失去响应。
    RenderProcessUnresponsive,
    /// GPU 进程意外退出。
    GpuProcessExited,
    /// 子框架渲染进程意外退出。
    FrameRenderProcessExited,
    /// 其他未知进程异常。
    Unknown,
}

impl fmt::Display for ProcessFailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BrowserProcessExited => f.write_str("browser_process_exited"),
            Self::RenderProcessExited => f.write_str("render_process_exited"),
            Self::RenderProcessUnresponsive => f.write_str("render_process_unresponsive"),
            Self::GpuProcessExited => f.write_str("gpu_process_exited"),
            Self::FrameRenderProcessExited => f.write_str("frame_render_process_exited"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

/// WebView 宿主向上层发出的导航、模式热切、异步结果与生命周期事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebViewEvent {
    /// 宿主异步创建完成并进入 `Active` 态。
    HostReady,
    /// 宿主异步创建失败。
    HostCreationFailed {
        /// 失败诊断原因。
        reason: String,
    },
    /// 页面开始导航。
    NavigationStarted {
        /// 目标 URL。
        url: String,
    },
    /// 页面导航完成。
    NavigationCompleted {
        /// 实际完成加载的 URL。
        url: String,
        /// 导航是否成功。
        is_success: bool,
        /// 可选 HTTP 状态码。
        http_status: Option<u16>,
        /// 可选底层 Web 错误状态码（成功时为 `None`）。
        web_error_status: Option<u32>,
    },
    /// 文档标题变化。
    TitleChanged {
        /// 最新页面标题。
        title: String,
    },
    /// 页面请求打开新窗口或弹窗（已被宿主拦截，交由上层决策）。
    NewWindowRequested {
        /// 目标窗口 URL。
        url: String,
    },
    /// 渲染模式热切成功。
    RenderModeChanged {
        /// 切换前模式。
        from: WebViewRenderMode,
        /// 切换后模式。
        to: WebViewRenderMode,
        /// 是否零重载保留了页面状态（DOM、滚动位置与媒体时间轴）。
        preserved_state: bool,
    },
    /// 渲染模式热切失败并已安全回滚至原模式。
    RenderModeSwitchRolledBack {
        /// 回滚后保持的原模式。
        from: WebViewRenderMode,
        /// 尝试切换的目标模式。
        attempted: WebViewRenderMode,
        /// 失败原因描述。
        reason: String,
    },
    /// 休眠状态发生变化。
    SuspendStateChanged {
        /// `true` 表示进入休眠，`false` 表示恢复活跃。
        suspended: bool,
    },
    /// 异步 `TrySuspend` 请求完成结果。
    SuspendCompleted {
        /// `Ok(true)` 表示已进入休眠，`Ok(false)` 表示被页面拒绝，`Err` 表示底层失败。
        result: Result<bool, WebViewError>,
    },
    /// 异步 `CapturePreview(PNG)` 静态截屏完成结果。
    PreviewPngCaptured {
        /// 成功时包含合法 PNG 字节流，失败时包含具体诊断错误。
        result: Result<WebViewPreviewPng, WebViewError>,
    },
    /// 离屏捕获能力不可用或发生降级。
    CaptureDegraded {
        /// 降级或不可用诊断原因。
        reason: String,
    },
    /// 静音状态发生变化。
    AudioMuteChanged {
        /// 最新静音状态。
        muted: bool,
    },
    /// 发生一次 `ProcessFailed` 并尝试自动恢复。
    ProcessFailed {
        /// 进程失败分类。
        kind: ProcessFailureKind,
        /// 当前连续崩溃次数。
        consecutive_failures: u32,
        /// 是否已成功自动恢复（未触发熔断）。
        recovered: bool,
    },
    /// 连续崩溃达到熔断阈值，宿主进入 `CircuitBroken` 终态。
    CircuitBreakerTripped {
        /// 触发熔断的最后一次进程失败分类。
        kind: ProcessFailureKind,
        /// 累计连续崩溃次数。
        consecutive_failures: u32,
    },
    /// 跨进程网页内容区捕获到 `F6` / `Shift+F6` 焦点逃生按键，请求宿主按方向环切地标。
    FocusEscapeRequested {
        /// `true` 表示 `Shift+F6`（向后），`false` 表示 `F6`（向前）。
        backwards: bool,
    },
}

/// 判断按键事件是否为有效的 `F6` / `Shift+F6` 焦点逃生请求。
///
/// 仅在宿主处于 [`WebViewLifecycleState::Active`]、按键为按下态、虚拟键码为 `VK_F6`（`0x75`）
/// 且未按住 `Ctrl`/`Alt` 时返回 `Some(shift)`（`true` 为向后，`false` 为向前）；
/// 其余按键（包括普通 `Tab`、抬起事件、组合快捷键）与非活跃态一律返回 `None`。
#[must_use]
pub const fn classify_focus_escape_key(
    virtual_key: u32,
    key_down: bool,
    shift: bool,
    ctrl: bool,
    alt: bool,
    lifecycle_state: WebViewLifecycleState,
) -> Option<bool> {
    const VK_F6: u32 = 0x75;
    if !matches!(lifecycle_state, WebViewLifecycleState::Active) {
        return None;
    }
    if !key_down || virtual_key != VK_F6 || ctrl || alt {
        return None;
    }
    Some(shift)
}

#[cfg(test)]
mod tests {
    use super::{WebViewLifecycleState, WebViewViewport, classify_focus_escape_key};

    #[test]
    fn viewport_from_logical_scales_to_physical_pixels_and_clamps_minimum() {
        let vp = WebViewViewport::from_logical(800.0, 600.0, 1.5);
        assert_eq!(vp.width, 1200);
        assert_eq!(vp.height, 900);
        assert!((vp.scale_factor - 1.5).abs() < f32::EPSILON);
        assert!(vp.is_valid());

        let tiny = WebViewViewport::from_logical(0.2, 0.0, 1.0);
        assert_eq!(tiny.width, 1);
        assert_eq!(tiny.height, 1);
        assert!(tiny.is_valid());

        let invalid_scale = WebViewViewport::from_logical(400.0, 300.0, 0.0);
        assert!(!invalid_scale.is_valid());
    }

    #[test]
    fn classify_focus_escape_key_matches_only_plain_f6_in_active_state() {
        const VK_F6: u32 = 0x75;
        const VK_TAB: u32 = 0x09;

        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                false,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            Some(false)
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                true,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            Some(true)
        );
        // 普通 Tab 与按键抬起、组合快捷键不受影响。
        assert_eq!(
            classify_focus_escape_key(
                VK_TAB,
                true,
                false,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            None
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                false,
                false,
                false,
                false,
                WebViewLifecycleState::Active
            ),
            None
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                false,
                true,
                false,
                WebViewLifecycleState::Active
            ),
            None
        );
        assert_eq!(
            classify_focus_escape_key(
                VK_F6,
                true,
                false,
                false,
                true,
                WebViewLifecycleState::Active
            ),
            None
        );
        // 非活跃生命周期状态下严禁触发焦点逃生。
        for inactive in [
            WebViewLifecycleState::Creating,
            WebViewLifecycleState::Suspended,
            WebViewLifecycleState::CircuitBroken,
            WebViewLifecycleState::Closed,
        ] {
            assert_eq!(
                classify_focus_escape_key(VK_F6, true, false, false, false, inactive),
                None
            );
            assert_eq!(
                classify_focus_escape_key(VK_F6, true, true, false, false, inactive),
                None
            );
        }
    }
}
