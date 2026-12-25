//! 窗口系统后端：将原生 Win32 事件翻译为引擎事件。
//!
//! 翻译过程刻意设计为单向且无损的：引擎层绝不会看到任何底层窗口库类型，
//! 从而可在不触及渲染器的前提下替换窗口库。
//!

use std::time::Instant;

use crate::floating::{FloatingWindowPolicy, WindowRole};
use crate::latency::LatencyTracker;
use crate::overlay_host::OcclusionMonitor;
use crate::pacing::{FramePacer, FramePacingConfig, PresentWaitPolicy};
use crate::resize::{Extent, ResizeAction, ResizeTracker};
use crate::win32_frame::WindowBackdropMaterial;

/// 窗口启动时的初始位置策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum WindowPosition {
    /// 默认居中于主显示器工作区（扣除任务栏后的可用区域）。
    #[default]
    CenterPrimary,
    /// 居中于当前鼠标指针所在显示器的工作区。
    CenterActiveMonitor,
    /// 交由操作系统默认策略决定（在无边框弹窗下自动应用工作区安全边距）。
    SystemDefault,
    /// 指定逻辑像素坐标（相对于目标显示器工作区左上角，按目标显示器 DPI 自动换算为物理像素）。
    Logical { x: i32, y: i32 },
    /// 指定屏幕物理像素坐标。
    Physical { x: i32, y: i32 },
}

/// 解析后的窗口初始物理摆放参数（屏幕物理坐标与客户区物理尺寸）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct WindowPlacement {
    /// 窗口左上角屏幕物理 X 坐标。
    pub x: i32,
    /// 窗口左上角屏幕物理 Y 坐标。
    pub y: i32,
    /// 窗口客户区物理像素宽度。
    pub width: i32,
    /// 窗口客户区物理像素高度。
    pub height: i32,
    /// 生效的最小跟踪物理像素宽度（用于 `WM_GETMINMAXINFO`）。
    pub min_track_width: i32,
    /// 生效的最小跟踪物理像素高度（用于 `WM_GETMINMAXINFO`）。
    pub min_track_height: i32,
}

/// 屏幕坐标系中的物理像素矩形。
///
/// 用于把窗口客户区锚定到桌面：`x` / `y` 是相对虚拟桌面原点的物理像素，
/// 宽度与高度为客户区的物理像素尺寸。布局仍只使用逻辑视口，不消费该矩形。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenRect {
    /// 客户区左上角屏幕物理 X 坐标。
    pub x: i32,
    /// 客户区左上角屏幕物理 Y 坐标。
    pub y: i32,
    /// 客户区物理像素宽度。
    pub width: u32,
    /// 客户区物理像素高度。
    pub height: u32,
}

impl ScreenRect {
    /// 构造一个屏幕物理矩形。
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 是否具有可用的面积。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// 窗口裁剪区域中的物理像素矩形（相对窗口左上角）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRegionRect {
    /// 矩形左上角 X 坐标（物理像素）。
    pub x: i32,
    /// 矩形左上角 Y 坐标（物理像素）。
    pub y: i32,
    /// 矩形宽度（物理像素）。
    pub width: u32,
    /// 矩形高度（物理像素）。
    pub height: u32,
}

impl WindowRegionRect {
    /// 构造一个窗口裁剪区域物理矩形。
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// 判断矩形面积是否为空（宽度或高度为 `0`）。
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// 窗口裁剪多边形的物理像素顶点坐标（相对窗口左上角）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRegionPoint {
    /// 顶点 X 坐标（物理像素）。
    pub x: i32,
    /// 顶点 Y 坐标（物理像素）。
    pub y: i32,
}

impl WindowRegionPoint {
    /// 构造一个窗口裁剪多边形顶点。
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// 窗口裁剪区域的单个几何图形。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowRegionShape {
    /// 物理像素矩形。
    Rect(WindowRegionRect),
    /// 物理像素多边形顶点序列（至少 3 个顶点构成有效区域）。
    Polygon(Vec<WindowRegionPoint>),
}

impl WindowRegionShape {
    /// 判断当前图形是否为空或退化（零面积矩形或少于 3 个顶点的多边形）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Rect(rect) => rect.is_empty(),
            Self::Polygon(points) => points.len() < 3,
        }
    }
}

/// 跨平台原生窗口裁剪区域（由多个几何图形的并集构成）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowRegion {
    /// 构成窗口可见与命中区域的几何图形列表。
    pub shapes: Vec<WindowRegionShape>,
}

impl WindowRegion {
    /// 从一组物理像素矩形构造窗口裁剪区域。
    #[must_use]
    pub fn from_rects(rects: impl IntoIterator<Item = WindowRegionRect>) -> Self {
        Self {
            shapes: rects.into_iter().map(WindowRegionShape::Rect).collect(),
        }
    }

    /// 从一组几何图形构造窗口裁剪区域。
    #[must_use]
    pub fn from_shapes(shapes: impl IntoIterator<Item = WindowRegionShape>) -> Self {
        Self {
            shapes: shapes.into_iter().collect(),
        }
    }

    /// 判断裁剪区域是否不包含任何有效图形。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shapes.iter().all(WindowRegionShape::is_empty)
    }
}

/// 单个显示器的可用工作区（扣除任务栏/停靠栏）物理几何与缩放因子。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplayWorkArea {
    /// 工作区左上角屏幕物理 X 坐标。
    pub x: i32,
    /// 工作区左上角屏幕物理 Y 坐标。
    pub y: i32,
    /// 工作区物理像素宽度。
    pub width: i32,
    /// 工作区物理像素高度。
    pub height: i32,
    /// 该显示器的有效 DPI 缩放因子（`1.0` 对应 96 DPI）。
    pub scale_factor: f64,
    /// 是否为主显示器。
    pub is_primary: bool,
}

/// 枚举当前系统所有显示器的可用工作区（非 Windows 平台返回空列表）。
#[must_use]
pub fn enumerate_monitor_work_areas() -> Vec<DisplayWorkArea> {
    #[cfg(windows)]
    {
        crate::win32_window::win32::enumerate_monitor_work_areas()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// 窗口表面的合成方式。
///
/// 它决定窗口内容能否与 DWM 后景材质（云母 / 亚克力）合成：不透明表面会把
/// 应用像素整块盖在系统材质之上，原生后景只剩窗口外框可见。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceAlpha {
    /// 不透明表面：根背景清屏 alpha 恒为 1，窗口永远遮住桌面。
    #[default]
    Opaque,
    /// 预乘 alpha 表面：根背景可全透明，让 DWM 材质从客户区透出。
    ///
    /// 驱动不支持预乘 alpha 时，交换链创建流程会回退为不透明；调用方只需表达
    /// 意图，不必自行探测能力。
    PreMultiplied,
}

/// 窗口圆角偏好（映射至 Win11 `DWMWA_WINDOW_CORNER_PREFERENCE`）。
///
/// 允许按窗口语义精细控制操作系统级窗口圆角策略，避免无边框窗口或幽灵覆盖层被迫硬编码统一圆角。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowCornerPreference {
    /// 交由操作系统默认策略决定（`DWMWCP_DEFAULT`）。
    #[default]
    Default,
    /// 禁用圆角，保持锐利直角（`DWMWCP_DONOTROUND`）。
    DoNotRound,
    /// 标准系统圆角（`DWMWCP_ROUND`）。
    Round,
    /// 小半径圆角（`DWMWCP_ROUNDSMALL`）。
    RoundSmall,
}

impl WindowCornerPreference {
    /// 转换为 Win32 `DWM_WINDOW_CORNER_PREFERENCE` 对应的原始整数枚举值。
    #[must_use]
    pub const fn dwm_corner_preference_raw(self) -> u32 {
        match self {
            Self::Default => 0,
            Self::DoNotRound => 1,
            Self::Round => 2,
            Self::RoundSmall => 3,
        }
    }
}

/// 幽灵窗（`Ghost`）的结构化用途标识。
///
/// 用于在并发创建多类幽灵窗时精确区分拖拽代理窗、拖出预览窗与业务自定义幽灵窗，
/// 避免依赖标题字符串或入队顺序猜测归属导致串台。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GhostPurpose {
    /// 跨窗拖拽跟随光标的代理幽灵窗。
    DragProxy,
    /// 悬停预览卡片溢出小窗边界时的池化原生透明浮窗用途（ADR-0133 预留扩展口）。
    PreviewPopup,
    /// 业务侧自定义幽灵窗用途标识。
    Custom(u64),
}

impl Default for GhostPurpose {
    fn default() -> Self {
        Self::Custom(0)
    }
}

/// 窗口启动配对令牌。
///
/// 用于在多个窗口或幽灵窗并发入队时按令牌精确匹配建窗载荷，
/// 避免仅依赖 FIFO 队列顺序导致的配对错位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowLaunchToken(pub u64);

impl WindowLaunchToken {
    /// 从全局单调递增分配器获取下一个唯一非零启动令牌。
    #[must_use]
    pub fn next() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_LAUNCH_TOKEN: AtomicU64 = AtomicU64::new(1);
        let raw = NEXT_LAUNCH_TOKEN.fetch_add(1, Ordering::Relaxed);
        if raw == 0 {
            Self(NEXT_LAUNCH_TOKEN.fetch_add(1, Ordering::Relaxed))
        } else {
            Self(raw)
        }
    }

    /// 返回令牌对应的原始 `u64` 数值。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// 单分辨率 RGBA8 窗口图标帧。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowIconFrame {
    /// 图标宽度（像素）。
    pub width: u32,
    /// 图标高度（像素）。
    pub height: u32,
    /// 行优先直通 RGBA8 像素数据（长度须等于 `width * height * 4`）。
    pub rgba: Vec<u8>,
}

impl WindowIconFrame {
    /// 构造并校验单帧 RGBA8 图标；若尺寸为零或字节长度不匹配则返回 `None`。
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    /// 检查当前帧的宽高与 RGBA8 字节长度是否合法。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.width > 0
            && self.height > 0
            && (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                == Some(self.rgba.len())
    }
}

/// 跨平台多分辨率窗口图标（用于任务栏、Alt+Tab 与标题栏小图标）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowIcon {
    /// 图标包含的各分辨率帧集合。
    pub frames: Vec<WindowIconFrame>,
}

impl WindowIcon {
    /// 从多分辨率帧集合构造窗口图标，自动过滤无效帧。
    #[must_use]
    pub fn from_frames(frames: Vec<WindowIconFrame>) -> Self {
        Self {
            frames: frames
                .into_iter()
                .filter(WindowIconFrame::is_valid)
                .collect(),
        }
    }

    /// 从单张 RGBA8 位图构造窗口图标。
    #[must_use]
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        Some(Self {
            frames: vec![WindowIconFrame::new(width, height, rgba)?],
        })
    }

    /// 图标是否不包含任何有效帧。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// 按目标边长选择最合适的图标帧：优先选不小于 `target_size` 的最小帧，
    /// 若全部帧均小于 `target_size`，则回退到最大可用帧。
    #[must_use]
    pub fn best_frame(&self, target_size: u32) -> Option<&WindowIconFrame> {
        let mut best_ge: Option<&WindowIconFrame> = None;
        let mut largest: Option<&WindowIconFrame> = None;
        for frame in self.frames.iter().filter(|f| f.is_valid()) {
            let side = frame.width.min(frame.height);
            if side >= target_size && best_ge.is_none_or(|cur| side < cur.width.min(cur.height)) {
                best_ge = Some(frame);
            }
            if largest.is_none_or(|cur| side > cur.width.min(cur.height)) {
                largest = Some(frame);
            }
        }
        best_ge.or(largest)
    }
}

/// 平台窗口的配置参数。
#[derive(Clone, Debug, PartialEq)]
pub struct WindowConfig {
    /// 窗口标题。
    pub title: String,
    /// 初始逻辑宽度。
    pub width: u32,
    /// 初始逻辑高度。
    pub height: u32,
    /// 是否允许用户调整窗口大小。
    pub resizable: bool,
    /// 系统是否绘制原生标题栏与边框。
    ///
    /// 采用客户端自绘装饰（CSD）的应用会关闭此项，并通过标题栏命中区域自行拖拽窗口。
    ///
    pub decorations: bool,
    /// 用户可将窗口缩小的最小逻辑宽度。
    pub min_width: u32,
    /// 用户可将窗口缩小的最小逻辑高度。
    pub min_height: u32,
    /// 用户可将窗口拉大的最大逻辑宽度（`None` 或 `Some(0)` 表示不限制）。
    pub max_width: Option<u32>,
    /// 用户可将窗口拉大的最大逻辑高度（`None` 或 `Some(0)` 表示不限制）。
    pub max_height: Option<u32>,
    /// 窗口启动时是否立即可见。
    pub visible: bool,
    /// 目标刷新间隔（默认对齐显示器刷新率策略下的回退初始参考值）。
    pub refresh: std::time::Duration,
    /// 双预算动态帧率节拍与呈现同步配置（默认常规对齐当前显示器、交互无上限低延迟）。
    pub frame_pacing: FramePacingConfig,
    /// 窗口启动时的初始位置策略（默认为主屏幕工作区居中 [`WindowPosition::CenterPrimary`]）。
    pub position: WindowPosition,
    /// 可选显式初始物理坐标（若为 `Some((x, y))`，优先于 `position` 在首次显示前应用）。
    pub initial_position: Option<(i32, i32)>,
    /// 窗口首次显示时是否直接以最大化状态呈现（避免先闪后跳）。
    pub initial_maximized: bool,
    /// 最大化冷启动时写入 `WINDOWPLACEMENT.rcNormalPosition` 的普通窗口几何（物理像素）。
    pub initial_normal_bounds: Option<ScreenRect>,
    /// 表面合成方式（默认为不透明）。
    ///
    /// 需要系统原生后景（云母 / 亚克力）从客户区透出的窗口必须选
    /// [`SurfaceAlpha::PreMultiplied`]，并按后景计划把根背景清屏 alpha 降到 0。
    pub surface_alpha: SurfaceAlpha,
    /// 窗口后景材质意图（默认为 `None` 即不开启后景）。
    ///
    /// 开启后景材质（如 `Some(WindowBackdropMaterial::Mica)`）时：
    /// 1. 框架自动将表面合成方式选为预乘 alpha（忽略显式设置的合成方式）；
    /// 2. 框架自动派生并下发清屏 alpha，让系统材质从客户区透出；
    /// 3. 当驱动不支持预乘或操作系统构建号不足时，自动退回不透明窗口（不发材质、清屏 alpha 钳回 1.0），
    ///    避免出现透明空壳或黑窗。
    ///
    /// `Some(WindowBackdropMaterial::None)` 与 `None` 语义一致，均表示关闭后景。
    /// 该字段只覆盖能直接映射到系统 DWM 取值的四档（`System`, `Mica`, `Tabbed`, `Acrylic`）；
    /// 实验档（如亚克力自定义色调、自绘纹理等）必须走外观意图账本组件。
    pub backdrop: Option<WindowBackdropMaterial>,
    /// 窗口在平台层的语义角色（标准窗口、幽灵覆盖层或灵动岛浮窗）。
    pub role: WindowRole,
    /// 浮窗行为策略（无激活、置顶、跳过任务栏、点击穿透、可拖拽）。
    pub floating_policy: FloatingWindowPolicy,
    /// 幽灵窗的结构化用途标识（非幽灵窗或未显式指定时为 `None`）。
    pub ghost_purpose: Option<GhostPurpose>,
    /// 可选的窗口启动配对令牌，用于在并发建窗场景下精确匹配建窗载荷。
    pub launch_token: Option<WindowLaunchToken>,
    /// 可选的跨平台多分辨率窗口图标（浅色主题或通用默认图标，建窗后自动应用至任务栏与系统标题栏）。
    pub window_icon: Option<WindowIcon>,
    /// 可选的深色主题专用多分辨率窗口图标（深色模式生效时优先于 `window_icon` 应用，未设置时自动回退至 `window_icon`）。
    pub dark_window_icon: Option<WindowIcon>,
    /// 窗口圆角偏好（默认 [`WindowCornerPreference::Default`]；幽灵窗默认 [`WindowCornerPreference::DoNotRound`]）。
    pub corner_preference: WindowCornerPreference,
    /// 无边框窗口是否扩展 1px 顶边 DWM 阴影帧（默认 `true`；幽灵窗默认 `false`）。
    pub borderless_shadow: bool,
    /// 是否向操作系统注册外部文件拖放接收（如 Win32 OLE `IDropTarget` / `DragAcceptFiles`、
    /// X11 `XdndAware` 与 Wayland `wl_data_device` 拖放接受；默认 `true`）。
    ///
    /// 关闭时平台层在窗口初始化与延迟挂载阶段均不注册系统级文件拖放回调；
    /// 幽灵覆盖层（[`WindowRole::Ghost`]）无论此开关取值均不接收外部文件拖放。
    pub enable_file_drop: bool,
    /// 是否为该窗口装配平台无障碍桥接（如 Win32 UI Automation 子类化适配器与 Linux AT-SPI 桥接；默认 `true`）。
    ///
    /// 关闭时平台层在窗口初始化与事件循环阶段均不创建或泵送无障碍子树。
    pub enable_a11y: bool,
    /// 是否将重型原生宿主集成（Win32 OLE Drop 注册）延迟至首帧呈现并显窗后执行。
    ///
    /// 当 `visible == false`（零白屏延迟显窗）时平台层会自动延迟挂载，无需显式开启此项。
    pub defer_post_present_integrations: bool,
    /// 是否在 Win32 `CreateWindowExW` 创建普通顶层窗时附加 `WS_EX_NOREDIRECTIONBITMAP`（默认 `false`）。
    ///
    /// 仅当已确认启用硬件 `Win32DComp` 交换链后端，且窗口为普通顶层窗（非幽灵窗、非纯穿透浮窗、
    /// 非弹出窗）时生效；Lavapipe 软光栅与回退路径必须保持 `false`。
    pub win32_no_redirection_bitmap: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Unbound UI".to_string(),
            width: 1280,
            height: 800,
            resizable: true,
            decorations: true,
            min_width: 320,
            min_height: 240,
            max_width: None,
            max_height: None,
            visible: true,
            refresh: crate::pacing::REFRESH_60,
            frame_pacing: FramePacingConfig::default(),
            position: WindowPosition::CenterPrimary,
            initial_position: None,
            initial_maximized: false,
            initial_normal_bounds: None,
            surface_alpha: SurfaceAlpha::Opaque,
            backdrop: None,
            role: WindowRole::Standard,
            floating_policy: FloatingWindowPolicy::default(),
            ghost_purpose: None,
            launch_token: None,
            window_icon: None,
            dark_window_icon: None,
            corner_preference: WindowCornerPreference::Default,
            borderless_shadow: true,
            enable_file_drop: true,
            enable_a11y: true,
            defer_post_present_integrations: false,
            win32_no_redirection_bitmap: false,
        }
    }
}

impl WindowConfig {
    /// 控制是否在 Win32 创建普通顶层窗时附加 `WS_EX_NOREDIRECTIONBITMAP`。
    #[must_use]
    pub const fn with_win32_no_redirection_bitmap(mut self, enabled: bool) -> Self {
        self.win32_no_redirection_bitmap = enabled;
        self
    }

    /// 控制是否向操作系统注册外部文件拖放接收。
    #[must_use]
    pub const fn with_file_drop(mut self, enabled: bool) -> Self {
        self.enable_file_drop = enabled;
        self
    }

    /// 控制是否为该窗口装配平台无障碍桥接。
    #[must_use]
    pub const fn with_a11y(mut self, enabled: bool) -> Self {
        self.enable_a11y = enabled;
        self
    }

    /// 控制是否将 Win32 OLE Drop 等重型集成推迟至首帧呈现后挂载。
    #[must_use]
    pub const fn with_defer_post_present_integrations(mut self, defer: bool) -> Self {
        self.defer_post_present_integrations = defer;
        self
    }

    /// 配置窗口双预算动态帧率节拍与呈现同步策略。
    #[must_use]
    pub const fn with_frame_pacing(mut self, frame_pacing: FramePacingConfig) -> Self {
        self.frame_pacing = frame_pacing;
        self
    }

    /// 设置窗口标题。
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// 设置窗口初始逻辑宽高。
    #[must_use]
    pub const fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// 设置窗口最小逻辑宽高。
    #[must_use]
    pub const fn with_min_size(mut self, min_width: u32, min_height: u32) -> Self {
        self.min_width = min_width;
        self.min_height = min_height;
        self
    }

    /// 设置窗口最大逻辑宽高（`None` 表示不限制对应轴）。
    #[must_use]
    pub const fn with_max_size(mut self, max_width: Option<u32>, max_height: Option<u32>) -> Self {
        self.max_width = max_width;
        self.max_height = max_height;
        self
    }

    /// 设置窗口初始位置策略。
    #[must_use]
    pub const fn with_position(mut self, position: WindowPosition) -> Self {
        self.position = position;
        self
    }

    /// 将窗口初始位置设为主显示器工作区居中。
    #[must_use]
    pub const fn centered(mut self) -> Self {
        self.position = WindowPosition::CenterPrimary;
        self
    }

    /// 将窗口初始位置设为当前鼠标所在显示器工作区居中。
    #[must_use]
    pub const fn centered_on_active_monitor(mut self) -> Self {
        self.position = WindowPosition::CenterActiveMonitor;
        self
    }

    /// 将窗口初始位置设为指定逻辑坐标（相对于目标显示器工作区左上角）。
    #[must_use]
    pub const fn at_logical(mut self, x: i32, y: i32) -> Self {
        self.position = WindowPosition::Logical { x, y };
        self
    }

    /// 将窗口初始位置设为指定屏幕物理坐标。
    #[must_use]
    pub const fn at_physical(mut self, x: i32, y: i32) -> Self {
        self.position = WindowPosition::Physical { x, y };
        self
    }

    /// 设置可选的首次显示前初始屏幕物理坐标覆盖。
    #[must_use]
    pub const fn with_initial_position(mut self, pos: Option<(i32, i32)>) -> Self {
        self.initial_position = pos;
        self
    }

    /// 设置窗口首次显示时是否直接最大化。
    #[must_use]
    pub const fn with_initial_maximized(mut self, maximized: bool) -> Self {
        self.initial_maximized = maximized;
        self
    }

    /// 设置最大化冷启动时用于还原的普通窗口几何（物理像素）。
    #[must_use]
    pub const fn with_initial_normal_bounds(mut self, bounds: ScreenRect) -> Self {
        self.initial_normal_bounds = Some(bounds);
        self
    }

    /// 设置表面合成方式。
    ///
    /// 原生后景（系统云母 / 亚克力）必须配合 [`SurfaceAlpha::PreMultiplied`]：不透明
    /// 交换链会把应用像素盖在系统材质上，材质只剩窗口外框可见。
    #[must_use]
    pub const fn with_surface_alpha(mut self, alpha: SurfaceAlpha) -> Self {
        self.surface_alpha = alpha;
        self
    }

    /// 设置窗口后景材质意图。
    #[must_use]
    pub const fn with_backdrop(mut self, backdrop: Option<WindowBackdropMaterial>) -> Self {
        self.backdrop = backdrop;
        self
    }

    /// 设置窗口圆角偏好（映射至 Win11 `DWMWA_WINDOW_CORNER_PREFERENCE`）。
    #[must_use]
    pub const fn with_corner_preference(mut self, preference: WindowCornerPreference) -> Self {
        self.corner_preference = preference;
        self
    }

    /// 设置无边框窗口是否启用 1px 顶边 DWM 阴影扩展。
    #[must_use]
    pub const fn with_borderless_shadow(mut self, enabled: bool) -> Self {
        self.borderless_shadow = enabled;
        self
    }

    /// 设置窗口语义角色，并同步更新对应的默认浮窗策略。
    #[must_use]
    pub const fn with_role(mut self, role: WindowRole) -> Self {
        self.role = role;
        self.floating_policy = FloatingWindowPolicy::for_role(role);
        self
    }

    /// 显式覆盖浮窗行为策略。
    #[must_use]
    pub const fn with_floating_policy(mut self, policy: FloatingWindowPolicy) -> Self {
        self.floating_policy = policy;
        self
    }

    /// 设置幽灵窗的结构化用途标识（同步写入配置与浮窗策略，保持双边一致）。
    #[must_use]
    pub const fn with_ghost_purpose(mut self, purpose: GhostPurpose) -> Self {
        self.ghost_purpose = Some(purpose);
        self.floating_policy.ghost_purpose = Some(purpose);
        self
    }

    /// 设置窗口启动配对令牌。
    #[must_use]
    pub const fn with_launch_token(mut self, token: WindowLaunchToken) -> Self {
        self.launch_token = Some(token);
        self
    }

    /// 设置窗口图标（浅色主题或通用默认图标，建窗后自动应用至任务栏与系统标题栏）。
    #[must_use]
    pub fn with_window_icon(mut self, icon: WindowIcon) -> Self {
        self.window_icon = Some(icon);
        self
    }

    /// 设置深色主题专用窗口图标（深色模式生效时优先应用，未设置时回退至 `window_icon`）。
    #[must_use]
    pub fn with_dark_window_icon(mut self, icon: WindowIcon) -> Self {
        self.dark_window_icon = Some(icon);
        self
    }

    /// 一次性设置浅色与深色两套窗口图标（运行期随主题自动热切换）。
    #[must_use]
    pub fn with_themed_window_icon(mut self, light: WindowIcon, dark: WindowIcon) -> Self {
        self.window_icon = Some(light);
        self.dark_window_icon = Some(dark);
        self
    }

    /// 按当前深浅主题解析应应用的窗口图标：深色优先取 `dark_window_icon`（缺失回退 `window_icon`），
    /// 浅色优先取 `window_icon`（缺失回退 `dark_window_icon`）。
    #[must_use]
    pub fn resolved_window_icon(&self, dark: bool) -> Option<&WindowIcon> {
        if dark {
            self.dark_window_icon.as_ref().or(self.window_icon.as_ref())
        } else {
            self.window_icon.as_ref().or(self.dark_window_icon.as_ref())
        }
    }

    /// 配置为幽灵透明覆盖层（无边框、不可缩放、无激活、置顶、跳过任务栏、鼠标穿透、方角且无阴影）。
    #[must_use]
    pub const fn ghost(mut self) -> Self {
        self.role = WindowRole::Ghost;
        self.floating_policy = FloatingWindowPolicy::ghost_default();
        self.decorations = false;
        self.resizable = false;
        self.corner_preference = WindowCornerPreference::DoNotRound;
        self.borderless_shadow = false;
        self.enable_file_drop = false;
        self
    }

    /// 配置为带明确用途标识的幽灵透明覆盖层（在多窗口协调器中按用途物理隔离，默认方角且无阴影）。
    #[must_use]
    pub const fn ghost_with_purpose(mut self, purpose: GhostPurpose) -> Self {
        self.role = WindowRole::Ghost;
        self.floating_policy = FloatingWindowPolicy::ghost_with_purpose(purpose);
        self.ghost_purpose = Some(purpose);
        self.decorations = false;
        self.resizable = false;
        self.corner_preference = WindowCornerPreference::DoNotRound;
        self.borderless_shadow = false;
        self.enable_file_drop = false;
        self
    }

    /// 配置为灵动岛浮窗宿主（无边框、无激活、置顶、跳过任务栏、接收点击、可拖拽）。
    #[must_use]
    pub const fn floating_island(mut self) -> Self {
        self.role = WindowRole::FloatingIsland;
        self.floating_policy = FloatingWindowPolicy::floating_island_default();
        self.decorations = false;
        self
    }

    /// 计算生效的最小逻辑尺寸。
    ///
    /// 若调用方仅设置了较小的 `width` / `height`（例如 800×600）而显式或隐式携带了更大的
    /// `min_width` / `min_height`，必须将最小尺寸钳制到不超过初始窗口尺寸，否则首次移动窗口
    /// 触发 `WM_GETMINMAXINFO` 时操作系统会强制把窗口拉大到 `min_width × min_height`。
    #[must_use]
    pub const fn effective_min_size(&self) -> (u32, u32) {
        let w = if self.width > 0 { self.width } else { 1 };
        let h = if self.height > 0 { self.height } else { 1 };
        let min_w = if self.min_width > w {
            w
        } else {
            self.min_width
        };
        let min_h = if self.min_height > h {
            h
        } else {
            self.min_height
        };
        (min_w, min_h)
    }

    /// 计算生效的最大逻辑尺寸（`None` 表示不限制对应轴）。
    ///
    /// `Some(0)` 视为不限制；若显式上限小于 [`Self::effective_min_size`]，
    /// 则钳制至不低于生效最小尺寸，避免向平台窗口管理器下发非法的 `min > max` 约束。
    #[must_use]
    pub const fn effective_max_size(&self) -> (Option<u32>, Option<u32>) {
        let (min_w, min_h) = self.effective_min_size();
        let max_w = match self.max_width {
            Some(w) if w > 0 => Some(if w < min_w { min_w } else { w }),
            _ => None,
        };
        let max_h = match self.max_height {
            Some(h) if h > 0 => Some(if h < min_h { min_h } else { h }),
            _ => None,
        };
        (max_w, max_h)
    }
}

/// 根据 [`WindowConfig`]、目标显示器工作区物理矩形 `(left, top, right, bottom)` 与 DPI 缩放因子，
/// 计算窗口初始物理位置与客户区物理尺寸。
#[must_use]
pub fn resolve_window_placement(
    config: &WindowConfig,
    work_area: (i32, i32, i32, i32),
    scale_factor: f64,
) -> WindowPlacement {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let (eff_min_w, eff_min_h) = config.effective_min_size();
    let (eff_max_w, eff_max_h) = config.effective_max_size();
    let mut logical_w = config.width.max(eff_min_w).max(1);
    let mut logical_h = config.height.max(eff_min_h).max(1);
    if let Some(max_w) = eff_max_w {
        logical_w = logical_w.min(max_w);
    }
    if let Some(max_h) = eff_max_h {
        logical_h = logical_h.min(max_h);
    }

    let width = (f64::from(logical_w) * scale).round().max(1.0) as i32;
    let height = (f64::from(logical_h) * scale).round().max(1.0) as i32;
    let min_track_width = if eff_min_w > 0 {
        (f64::from(eff_min_w) * scale).round().max(1.0) as i32
    } else {
        0
    };
    let min_track_height = if eff_min_h > 0 {
        (f64::from(eff_min_h) * scale).round().max(1.0) as i32
    } else {
        0
    };

    let (work_left, work_top, work_right, work_bottom) = work_area;
    let work_w = work_right.saturating_sub(work_left).max(1);
    let work_h = work_bottom.saturating_sub(work_top).max(1);

    let (x, y) = if let Some((ix, iy)) = config.initial_position {
        (ix, iy)
    } else {
        match config.position {
            WindowPosition::CenterPrimary | WindowPosition::CenterActiveMonitor => {
                let cx = work_left.saturating_add((work_w.saturating_sub(width) / 2).max(0));
                let cy = work_top.saturating_add((work_h.saturating_sub(height) / 2).max(0));
                (cx, cy)
            }
            WindowPosition::Logical { x, y } => (
                work_left.saturating_add((f64::from(x) * scale).round() as i32),
                work_top.saturating_add((f64::from(y) * scale).round() as i32),
            ),
            WindowPosition::Physical { x, y } => (x, y),
            WindowPosition::SystemDefault => {
                let offset = (48.0 * scale).round() as i32;
                (
                    work_left.saturating_add(offset.min(work_w.saturating_sub(width).max(0))),
                    work_top.saturating_add(offset.min(work_h.saturating_sub(height).max(0))),
                )
            }
        }
    };

    WindowPlacement {
        x,
        y,
        width,
        height,
        min_track_width,
        min_track_height,
    }
}

/// 修饰键集合的当前状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub meta: bool,
}

/// 按键或按钮的按下/释放状态。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ButtonState {
    Pressed,
    Released,
}

/// 鼠标按键。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    /// 鼠标后退侧键（Win32 `XBUTTON1`）。
    Back,
    /// 鼠标前进侧键（Win32 `XBUTTON2`）。
    Forward,
    Other(u16),
}

impl MouseButton {
    /// 将 Win32 `WM_XBUTTONDOWN` / `WM_XBUTTONUP` 的高位 `xbutton` 编号映射为 [`MouseButton`]。
    #[must_use]
    pub const fn from_win32_xbutton(xbutton: u16) -> Self {
        match xbutton {
            1 => Self::Back,
            2 => Self::Forward,
            other => Self::Other(other),
        }
    }
}

/// 键盘按键，扁平化为引擎关心的少数几类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlatformKey {
    /// 可打印字符。
    Character(String),
    /// 具名按键，如 `Enter` 或 `ArrowLeft`。
    Named(String),
    /// 其余按键，由平台扫描码标识。
    Other(u32),
}

/// 引擎层需要了解的所有窗口事件。
#[derive(Clone, Debug, PartialEq)]
pub enum PlatformEvent {
    /// 操作系统调整了窗口尺寸。
    Resized(Extent),
    /// 必须按该尺寸重建交换链。
    RecreateSwapchain(Extent),
    /// 系统缩放因子发生变化。
    ScaleFactorChanged(f64),
    /// 窗口在屏幕上的位置发生变化（客户区左上角物理坐标）。
    ///
    /// 尺寸不变而位置改变时也会触发；依赖屏幕锚点的后景必须借此刷新。
    Moved { x: i32, y: i32 },
    /// 指针移动，坐标为相对于窗口的逻辑像素。
    CursorMoved { x: f64, y: f64 },
    /// 原始指针位移，单位为设备像素。
    PointerRaw { dx: f64, dy: f64 },
    /// 鼠标按键状态发生变化。
    MouseInput {
        state: ButtonState,
        button: MouseButton,
    },
    /// 鼠标滚轮转动，单位为逻辑行。
    ///
    /// Windows 上报像素增量；此处将其换算为行数，使引擎无需关心平台滚动粒度。
    ///
    MouseWheel { delta_x: f64, delta_y: f64 },
    /// 键盘按键状态发生变化。
    KeyInput {
        state: ButtonState,
        key: PlatformKey,
        repeat: bool,
        /// 物理硬件扫描码（`0` 表示未知或合成事件）。
        scan_code: u32,
        /// 经物理扫描码还原的原始键位（用于 IME `VK_PROCESSKEY` 吞键时区分物理键）。
        physical_key: Option<PlatformKey>,
    },
    /// 修饰键状态发生变化。
    ModifiersChanged(Modifiers),
    /// 窗口获得或失去焦点。
    Focused(bool),
    /// 顶层窗口激活态发生变化（与客户区键盘焦点解耦；焦点让渡给嵌入式子窗口时仍为 `true`）。
    ActiveChanged(bool),
    /// 窗口变为可见或隐藏。
    VisibilityChanged(bool),
    /// 窗口被其他不透明窗口完全遮挡或恢复未被遮挡。
    Occluded(bool),
    /// 窗口进入或退出最小化状态。
    Minimized(bool),
    /// 系统的浅色 / 深色主题偏好发生变化。
    ThemeChanged { dark: bool },
    /// 操作系统主题强调色发生变化（sRGB8 RGBA）。
    SystemAccentChanged { color: [u8; 4] },
    /// 操作系统透明效果开关发生变化（如 Windows `EnableTransparency`）。
    TransparencyChanged { enabled: bool },
    /// 操作系统区域或日期时间格式偏好发生变化（如 Windows `WM_SETTINGCHANGE` 携带 `"intl"`）。
    LocaleFormatChanged,
    /// 操作系统桌面壁纸发生变化（如 Windows `SPI_SETDESKWALLPAPER`）。
    WallpaperChanged,
    /// 显示器拓扑、分辨率或旋转方向发生变化（如 Windows `WM_DISPLAYCHANGE`）。
    DisplayTopologyChanged,
    /// 窗口所在显示器发生变化（携带新显示器的平台句柄标识，如 Win32 `HMONITOR`）。
    MonitorChanged { monitor_id: isize },
    /// 操作系统虚拟桌面切换或当前虚拟桌面独立壁纸变更。
    VirtualDesktopChanged,
    /// 操作系统会话状态（锁屏/解锁/会话切换）或电源状态（休眠/恢复）发生变化。
    SystemSession(SystemSessionEvent),
    /// 操作系统高对比度模式开关发生变化（如 Windows `WM_THEMECHANGED` / `SPI_GETHIGHCONTRAST`）。
    HighContrastChanged { enabled: bool },
    /// 操作系统剪贴板内容发生变化（如 Windows `WM_CLIPBOARDUPDATE` 附带 `GetClipboardSequenceNumber()`）。
    ClipboardChanged { sequence_number: u64 },
    /// 有文件正在窗口上方拖拽悬停或移动（携带原子批量路径、逻辑坐标与修饰键）。
    FileHover(PlatformFileDropEvent),
    /// 有文件被拖放到窗口中（携带原子批量路径、逻辑坐标与修饰键）。
    FileDrop(PlatformFileDropEvent),
    /// 文件拖拽离开窗口且未放下。
    FileHoverCancelled,
    /// 输入法（IME）组合或提交事件。
    Ime(ImeEvent),
    /// 操作系统请求绘制新的一帧。
    RedrawRequested,
    /// 窗口失去操作系统级指针捕获（如 Win32 `WM_CAPTURECHANGED`、系统弹窗抢占或切窗中断）。
    CaptureLost,
    /// 归属于当前窗口的原生弹出窗已关闭（如宿主最小化、隐藏或关闭引发级联回收）。
    PopupDismissed { id: u64 },
    /// 用户点击非客户区最小化按钮（如 Win32 `HTMINBUTTON`）且窗口启用了受控最小化拦截。
    MinimizeRequested,
    /// 用户请求关闭窗口。
    CloseRequested,
}

/// 操作系统会话锁定/切换与电源休眠/恢复事件。
///
/// 由平台后端在捕获 Win32 `WM_WTSSESSION_CHANGE` / `WM_POWERBROADCAST` 或 Linux D-Bus
/// （`org.freedesktop.login1` / `ScreenSaver`）等系统广播后统一映射，
/// 供应用层在不触碰底层 OS 句柄的前提下响应锁屏、切换用户与休眠恢复。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemSessionEvent {
    /// 用户锁定屏幕（如 Win32 `WTS_SESSION_LOCK`）。
    SessionLocked,
    /// 用户解锁屏幕（如 Win32 `WTS_SESSION_UNLOCK`）。
    SessionUnlocked,
    /// 控制台或远程会话断开、用户切换或注销（如 Win32 `WTS_CONSOLE_DISCONNECT`、`WTS_REMOTE_DISCONNECT`、`WTS_SESSION_LOGOFF`）。
    SessionSwitched,
    /// 系统即将挂起或休眠（如 Win32 `PBT_APMSUSPEND`）。
    PowerSuspending,
    /// 系统从挂起或休眠恢复（如 Win32 `PBT_APMRESUMEAUTOMATIC`、`PBT_APMRESUMESUSPEND`、`PBT_APMRESUMECRITICAL`）。
    PowerResumed,
}

/// 操作系统入站文件拖放事件载荷（携带原子批量路径、窗口逻辑坐标与修饰键状态）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlatformFileDropEvent {
    /// 本次入站拖放包含的完整文件路径列表（部分平台悬停阶段可能尚未解析路径，允许为空）。
    pub paths: Vec<std::path::PathBuf>,
    /// 相对目标窗口客户区的逻辑坐标（DPI 缩放后）；无法获取时为 `None`。
    pub pos: Option<(f32, f32)>,
    /// 拖拽悬停或放下时的键盘修饰键状态。
    pub modifiers: Modifiers,
}

impl PlatformFileDropEvent {
    /// 构造带原子批量路径、可选逻辑坐标与修饰键的入站文件拖放事件载荷。
    #[must_use]
    pub const fn new(
        paths: Vec<std::path::PathBuf>,
        pos: Option<(f32, f32)>,
        modifiers: Modifiers,
    ) -> Self {
        Self {
            paths,
            pos,
            modifiers,
        }
    }
}

/// 输入法（IME）事件。
///
/// 引擎绝不会看到底层窗口库类型；后端将平台 IME 事件翻译为该精简枚举，
/// 并由 [`PlatformState::ime`] 维护组合串供应用渲染。
///
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeEvent {
    /// IME 已就绪，可接收组合输入。
    Enabled,
    /// 组合字符串发生变化。
    ///
    /// 元组包含组合字符串及选区字节范围。
    Preedit(String, Option<(usize, usize)>),
    /// 组合输入已确认；插入该文本。
    Commit(String),
    /// IME 已关闭。
    Disabled,
}

/// 输入法的实时状态。
///
/// 只描述当前组合输入：是否启用、组合字符串与其选区。平台 IME 事件是应用侧
/// 唯一输入法来源，提交文本不再在此缓冲，因此不存在需要宿主轮询的提交通道。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeState {
    /// 当前聚焦控件是否启用了 IME。
    pub enabled: bool,
    /// 组合字符串；无组合时为空。
    pub preedit: String,
    /// 组合选区的字节范围。
    pub selection: Option<(usize, usize)>,
}

impl ImeState {
    /// 应用一条平台 IME 事件。
    pub fn apply(&mut self, event: &ImeEvent) {
        match event {
            ImeEvent::Enabled => self.enabled = true,
            ImeEvent::Preedit(text, selection) => {
                // 组合串到达即表明输入法正在持有文本：与下发给应用的启用标志
                // 保持一致，宿主据此忽略被输入法消耗的物理字符键。
                self.enabled = true;
                self.preedit.clone_from(text);
                self.selection = *selection;
            }
            ImeEvent::Commit(_) => {
                // 组合结束即释放输入法对文本的持有权；提交内容由事件通道直达应用，
                // 不再需要宿主忽略物理字符键。
                self.enabled = false;
                self.preedit.clear();
                self.selection = None;
            }
            ImeEvent::Disabled => {
                self.enabled = false;
                self.preedit.clear();
                self.selection = None;
            }
        }
    }

    /// 应当在光标处绘制的组合字符串。
    #[must_use]
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// 当前是否正处于 IME 组合预编辑态（存在非空预编辑串）。
    #[must_use]
    pub fn is_preedit_active(&self) -> bool {
        self.enabled && !self.preedit.is_empty()
    }

    /// 丢弃当前组合输入（例如焦点移走时）。
    pub fn clear(&mut self) {
        self.preedit.clear();
        self.selection = None;
    }
}

/// 创建或运行窗口时抛出的错误。
#[derive(Debug)]
pub enum PlatformError {
    /// 窗口系统拒绝了该请求。
    Window(String),
    /// 无法创建事件循环。
    EventLoop(String),
}

impl core::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Window(message) => write!(f, "window error: {message}"),
            Self::EventLoop(message) => write!(f, "event loop error: {message}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// 平台层的实时状态。
///
/// 引擎每帧需要轮询的所有状态均集中于此，且其中没有任何字段依赖外部窗口库。
///
#[derive(Debug)]
pub struct PlatformState {
    /// 窗口尺寸调整记账。
    pub resize: ResizeTracker,
    /// 输入到光子延迟统计。
    pub latency: LatencyTracker,
    /// 帧率节拍控制。
    pub pacer: FramePacer,
    /// 呈现同步策略。
    pub present: PresentWaitPolicy,
    /// 当前系统缩放因子。
    pub scale_factor: f64,
    /// 当前处于按住状态的修饰键。
    ///
    /// 快捷键仅在与修饰键结合时才有意义，因此状态中保留了修饰键信息：
    /// 仅从事件流读取修饰键状态的应用需要自行追踪。
    ///
    pub modifiers: Modifiers,
    /// 窗口当前是否拥有焦点。
    pub focused: bool,
    /// 窗口当前是否可见。
    pub visible: bool,
    /// 窗口当前是否被完全遮挡。
    pub occluded: bool,
    /// 窗口当前是否处于最小化状态。
    pub minimized: bool,
    /// 窗口遮挡状态监测器。
    pub occlusion: OcclusionMonitor,
    /// 输入法组合串与已提交文本。
    pub ime: ImeState,
    /// 当前处于按下状态的鼠标按键位掩码（用于区分按键拖拽与普通无按键悬停）。
    pressed_mouse_buttons: u32,
    /// 窗口当前是否持有指针捕获（捕获期间移动进入低延迟交互加速窗口）。
    pub pointer_captured: bool,
    /// 当前活跃的拖拽缩放不动边锚点（由 Win32 `WM_SIZING` 更新，`WM_EXITSIZEMOVE` 及取消路径清零）。
    resize_anchor: crate::resize::ResizeAnchor,
    /// 是否处于 Win32 模态拖拽/缩放循环（`nc_mouse_down_or_sizemove`）期间。
    modal_resize_active: bool,
    /// 底层窗口表面刚被映射或暴露（如 X11 `MapNotify`/`Expose`），要求下一帧绕过零变化短路强制重新呈帧。
    surface_exposed: bool,
}

impl PlatformState {
    /// 为新创建的窗口初始化平台状态。
    #[must_use]
    pub fn new(config: &WindowConfig, extent: Extent, present: PresentWaitPolicy) -> Self {
        let initial_hz = crate::pacing::initial_refresh_hz_from_interval(config.refresh);
        let mut pacer = FramePacer::with_config(config.frame_pacing, initial_hz);
        pacer.set_visible(config.visible);
        let mut occlusion = OcclusionMonitor::new();
        occlusion.set_visible(config.visible);
        Self {
            resize: ResizeTracker::with_default_settle(extent),
            latency: LatencyTracker::new(),
            pacer,
            present,
            scale_factor: 1.0,
            modifiers: Modifiers::default(),
            focused: true,
            visible: config.visible,
            occluded: false,
            minimized: false,
            occlusion,
            ime: ImeState::default(),
            pressed_mouse_buttons: 0,
            pointer_captured: false,
            resize_anchor: crate::resize::ResizeAnchor::NONE,
            modal_resize_active: false,
            surface_exposed: false,
        }
    }

    /// 同步原生窗口的指针捕获状态。
    pub fn set_pointer_captured(&mut self, captured: bool) {
        self.pointer_captured = captured;
    }

    /// 读取当前活跃的拖拽缩放不动边锚点。
    #[must_use]
    pub const fn resize_anchor(&self) -> crate::resize::ResizeAnchor {
        self.resize_anchor
    }

    /// 更新当前活跃的拖拽缩放不动边锚点。
    pub fn set_resize_anchor(&mut self, anchor: crate::resize::ResizeAnchor) {
        self.resize_anchor = anchor;
    }

    /// 当前是否处于模态拖拽/缩放状态。
    #[must_use]
    pub const fn is_modal_resize_active(&self) -> bool {
        self.modal_resize_active
    }

    /// 更新模态拖拽/缩放状态标志。
    pub fn set_modal_resize_active(&mut self, active: bool) {
        self.modal_resize_active = active;
    }

    /// 标记底层窗口表面刚被映射或暴露，要求下一帧绕过零变化短路并强制提交呈帧。
    pub fn mark_surface_exposed(&mut self) {
        self.surface_exposed = true;
    }

    /// 消费并返回底层窗口表面暴露强制呈帧标记。
    #[must_use]
    pub fn take_surface_exposed(&mut self) -> bool {
        std::mem::take(&mut self.surface_exposed)
    }

    /// 当前是否存在任意鼠标按键处于按下状态。
    #[must_use]
    pub const fn has_pressed_mouse_button(&self) -> bool {
        self.pressed_mouse_buttons != 0
    }

    /// 当前指针移动是否属于按键拖拽或指针捕获期间的主动交互。
    #[must_use]
    pub const fn is_pointer_dragging_or_captured(&self) -> bool {
        self.pressed_mouse_buttons != 0 || self.pointer_captured
    }

    /// 当前是否正处于 IME 组合预编辑态。
    #[must_use]
    pub fn ime_preedit_active(&self) -> bool {
        self.ime.is_preedit_active()
    }

    /// 告知平台层渲染器实际获取到的设备扩展。
    ///
    /// 窗口创建早于 Vulkan 设备，因此构造时无法推导呈现策略。应用在
    /// [`crate::backend::PlatformApp::resumed`] 中创建设备并在此回传扩展列表；
    /// 若缺少此步骤，策略将停留在“无扩展”回退模式，永远不会走低延迟呈现路径。
    ///
    ///
    ///
    pub fn set_present_extensions(&mut self, extensions: &[String]) {
        self.present = PresentWaitPolicy::from_extensions(extensions);
    }

    /// 轮询缩放追踪器，并提交已稳定的尺寸。
    ///
    /// 稳定窗口需要一个**不**依赖后续缩放事件到达的时钟滴答。拖拽风暴以最后
    /// 一条事件收尾，若此后不再有事件到达，最后那个尺寸将永远无法提交——
    /// 窗口会永远停留在陈旧尺寸上。
    ///
    ///
    /// 当必须重建交换链时返回新尺寸。
    pub fn poll_resize(&mut self, now: Instant) -> Option<Extent> {
        match self.resize.poll(now) {
            ResizeAction::None => None,
            ResizeAction::Recreate(extent) => Some(extent),
        }
    }
}

/// 将平台事件应用到共享状态。
///
/// 返回引擎必须响应的事件列表。
pub fn apply(state: &mut PlatformState, event: &PlatformEvent, now: Instant) -> Vec<PlatformEvent> {
    let mut out = Vec::with_capacity(if matches!(event, PlatformEvent::Resized(_)) {
        2
    } else {
        1
    });
    match event {
        PlatformEvent::Resized(extent) => {
            // 窗口尺寸发生了变化。必须通知应用：需要按新尺寸重新计算布局，
            // 且交换链必须随之重建。
            //
            //
            // 该事件过去曾在此被吞掉，导致窗口已改变大小而渲染器仍按旧尺寸绘制——
            // 用户看到的就是被拉伸的画面。
            //
            state.pacer.request_immediate(now);
            out.push(PlatformEvent::Resized(*extent));
            if let ResizeAction::Recreate(new) = state.resize.on_resized(*extent, now) {
                out.push(PlatformEvent::RecreateSwapchain(new));
            }
        }
        PlatformEvent::Moved { .. } => {
            // 仅在由 `WM_SIZING` 触发的左/上边缘拖拽缩放期间（`resize_anchor.is_active()`）
            // 抑制 `Moved` 的 `pacer.request_immediate(now)`，统一由紧随的 `WM_SIZE` 驱动同步刷帧；
            // 纯标题栏拖拽移动窗口（未触发 `WM_SIZING`，`resize_anchor == NONE`）照常唤醒。
            if !state.resize_anchor.is_active() {
                state.pacer.request_immediate(now);
            }
            out.push(event.clone());
        }
        PlatformEvent::ScaleFactorChanged(factor) => {
            let safe_factor = if factor.is_finite() && *factor > 0.0 {
                *factor
            } else if state.scale_factor.is_finite() && state.scale_factor > 0.0 {
                state.scale_factor
            } else {
                1.0
            };
            state.scale_factor = safe_factor;
            // 应用按逻辑单位布局，因此必须获知设备缩放比，以使输入、字形光栅化
            // 与相机保持在同一坐标系中。
            state.pacer.request_immediate(now);
            out.push(PlatformEvent::ScaleFactorChanged(safe_factor));
        }
        PlatformEvent::CursorMoved { .. } => {
            state.latency.on_input(now);
            // 仅按键拖拽或指针捕获期间的移动在平台层直接进入低延迟交互加速窗口；
            // 普通无按键悬停仅刷新活跃时间戳，由上层按是否产生有效脏标决定是否升级。
            if state.is_pointer_dragging_or_captured() {
                state.pacer.note_interaction(now);
            } else {
                state.pacer.note_activity(now);
            }
            out.push(event.clone());
        }
        PlatformEvent::PointerRaw { .. } => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::MouseInput {
            state: btn_state,
            button,
        } => {
            let bit = mouse_button_bit(*button);
            match btn_state {
                ButtonState::Pressed => state.pressed_mouse_buttons |= bit,
                ButtonState::Released => state.pressed_mouse_buttons &= !bit,
            }
            state.latency.on_input(now);
            // 鼠标点击/松手进入主动交互低延迟预算，由双预算节拍器门控出帧。
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::MouseWheel { .. } => {
            state.latency.on_input(now);
            // 滚轮/缩放手势进入主动交互低延迟预算。
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::KeyInput { .. } => {
            state.latency.on_input(now);
            // 全部键盘输入（含长按 repeat == true 与松键）均自动进入主动交互低延迟预算。
            state.pacer.note_interaction(now);
            out.push(event.clone());
        }
        PlatformEvent::ModifiersChanged(mods) => {
            // 应用需要修饰键状态来解析快捷键。
            state.modifiers = *mods;
            out.push(PlatformEvent::ModifiersChanged(*mods));
        }
        PlatformEvent::Focused(focused) => {
            state.focused = *focused;
            if !*focused {
                state.pressed_mouse_buttons = 0;
                state.pointer_captured = false;
            }
            state.pacer.set_focused(*focused);
            state.occlusion.set_focused(*focused);
            state.pacer.note_activity(now);
            if *focused {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::Focused(*focused));
        }
        PlatformEvent::ActiveChanged(active) => {
            state.pacer.note_activity(now);
            if *active {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::ActiveChanged(*active));
        }
        PlatformEvent::VisibilityChanged(visible) => {
            state.visible = *visible;
            state.pacer.set_visible(*visible);
            state.occlusion.set_visible(*visible);
            if *visible {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::VisibilityChanged(*visible));
        }
        PlatformEvent::Occluded(occluded) => {
            state.occluded = *occluded;
            state.pacer.set_occluded(*occluded);
            state.occlusion.set_occluded(*occluded);
            if !*occluded {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::Occluded(*occluded));
        }
        PlatformEvent::Minimized(minimized) => {
            state.minimized = *minimized;
            state.pacer.set_minimized(*minimized);
            state.occlusion.set_minimized(*minimized);
            if !*minimized {
                state.pacer.request_frame(now);
            }
            out.push(PlatformEvent::Minimized(*minimized));
        }
        PlatformEvent::ThemeChanged { dark } => {
            out.push(PlatformEvent::ThemeChanged { dark: *dark });
        }
        PlatformEvent::SystemAccentChanged { color } => {
            out.push(PlatformEvent::SystemAccentChanged { color: *color });
        }
        PlatformEvent::TransparencyChanged { enabled } => {
            out.push(PlatformEvent::TransparencyChanged { enabled: *enabled });
        }
        PlatformEvent::LocaleFormatChanged => {
            out.push(PlatformEvent::LocaleFormatChanged);
        }
        PlatformEvent::WallpaperChanged => {
            out.push(PlatformEvent::WallpaperChanged);
        }
        PlatformEvent::DisplayTopologyChanged => {
            out.push(PlatformEvent::DisplayTopologyChanged);
        }
        PlatformEvent::MonitorChanged { monitor_id } => {
            out.push(PlatformEvent::MonitorChanged {
                monitor_id: *monitor_id,
            });
        }
        PlatformEvent::VirtualDesktopChanged => {
            out.push(PlatformEvent::VirtualDesktopChanged);
        }
        PlatformEvent::SystemSession(session) => {
            out.push(PlatformEvent::SystemSession(*session));
        }
        PlatformEvent::HighContrastChanged { enabled } => {
            out.push(PlatformEvent::HighContrastChanged { enabled: *enabled });
        }
        PlatformEvent::ClipboardChanged { sequence_number } => {
            out.push(PlatformEvent::ClipboardChanged {
                sequence_number: *sequence_number,
            });
        }
        PlatformEvent::FileHover(ev) => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(PlatformEvent::FileHover(ev.clone()));
        }
        PlatformEvent::FileDrop(ev) => {
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(PlatformEvent::FileDrop(ev.clone()));
        }
        PlatformEvent::FileHoverCancelled => out.push(PlatformEvent::FileHoverCancelled),
        PlatformEvent::Ime(ime) => {
            state.ime.apply(ime);
            state.latency.on_input(now);
            state.pacer.note_interaction(now);
            out.push(PlatformEvent::Ime(ime.clone()));
        }
        PlatformEvent::CaptureLost => {
            state.pointer_captured = false;
            state.pressed_mouse_buttons = 0;
            state.latency.on_input(now);
            state.pacer.request_frame(now);
            out.push(PlatformEvent::CaptureLost);
        }
        PlatformEvent::RedrawRequested => {
            state.pacer.request_frame(now);
            out.push(PlatformEvent::RedrawRequested);
        }
        PlatformEvent::PopupDismissed { id } => {
            out.push(PlatformEvent::PopupDismissed { id: *id });
        }
        PlatformEvent::MinimizeRequested => out.push(PlatformEvent::MinimizeRequested),
        PlatformEvent::CloseRequested => out.push(PlatformEvent::CloseRequested),
        PlatformEvent::RecreateSwapchain(extent) => {
            out.push(PlatformEvent::RecreateSwapchain(*extent));
        }
    }
    out
}

#[inline]
const fn mouse_button_bit(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::Back => 1 << 3,
        MouseButton::Forward => 1 << 4,
        MouseButton::Other(code) => 1u32 << (5 + (code % 27)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pacing::PresentSync;

    /// 默认窗口配置应居中于主屏幕工作区，且将 `min_width` / `min_height` 钳制在 `width` / `height` 之内，
    /// 避免示例程序（如 800×600）在移动窗口触发 `WM_GETMINMAXINFO` 时突然跳变到 960 宽度。
    #[test]
    fn default_window_config_centers_on_primary_and_never_jumps_size_on_move() {
        let example_cfg = WindowConfig {
            title: "01 — Hello Counter".to_string(),
            width: 800,
            height: 600,
            ..Default::default()
        };
        assert_eq!(example_cfg.position, WindowPosition::CenterPrimary);
        let (min_w, min_h) = example_cfg.effective_min_size();
        assert!(min_w <= example_cfg.width);
        assert!(min_h <= example_cfg.height);

        let placement = resolve_window_placement(&example_cfg, (0, 0, 1920, 1040), 1.0);
        assert_eq!(placement.width, 800);
        assert_eq!(placement.height, 600);
        assert_eq!(placement.x, (1920 - 800) / 2);
        assert_eq!(placement.y, (1040 - 600) / 2);
        assert!(placement.min_track_width <= placement.width);
        assert!(placement.min_track_height <= placement.height);
    }

    /// 即使调用方显式指定了大于初始宽高的 `min_width` / `min_height`，`effective_min_size`
    /// 也会将其钳制到不超过初始宽高，杜绝移动窗口时的尺寸跳变。
    #[test]
    fn effective_min_size_clamps_oversized_minimums_to_initial_dimensions() {
        let cfg = WindowConfig {
            width: 800,
            height: 600,
            min_width: 960,
            min_height: 720,
            ..Default::default()
        };
        assert_eq!(cfg.effective_min_size(), (800, 600));
        let placement = resolve_window_placement(&cfg, (0, 0, 2560, 1400), 1.5);
        assert_eq!(placement.width, 1200);
        assert_eq!(placement.height, 900);
        assert_eq!(placement.min_track_width, 1200);
        assert_eq!(placement.min_track_height, 900);
    }

    /// `WindowConfig::effective_max_size` 应将 `Some(0)` 视为无上限、将小于生效最小尺寸的上限
    /// 钳制到不低于最小尺寸，并在 `resolve_window_placement` 中正确约束初始物理尺寸。
    #[test]
    fn effective_max_size_normalizes_bounds_and_clamps_initial_placement() {
        let default_cfg = WindowConfig::default();
        assert_eq!(default_cfg.effective_max_size(), (None, None));

        let zero_cfg = WindowConfig::default().with_max_size(Some(0), Some(0));
        assert_eq!(zero_cfg.effective_max_size(), (None, None));

        let inverted_cfg = WindowConfig::default()
            .with_size(800, 600)
            .with_min_size(500, 400)
            .with_max_size(Some(300), Some(1000));
        assert_eq!(inverted_cfg.effective_max_size(), (Some(500), Some(1000)));
        let placement = resolve_window_placement(&inverted_cfg, (0, 0, 1920, 1040), 1.5);
        assert_eq!(placement.width, 750);
        assert_eq!(placement.height, 900);

        let capped_cfg = WindowConfig::default()
            .with_size(1600, 1200)
            .with_min_size(400, 300)
            .with_max_size(Some(1000), Some(700));
        let capped = resolve_window_placement(&capped_cfg, (0, 0, 2560, 1440), 1.0);
        assert_eq!(capped.width, 1000);
        assert_eq!(capped.height, 700);
    }

    /// 窗口位置策略支持逻辑坐标、物理坐标与主屏/活动显示器居中配置。
    #[test]
    fn custom_window_positions_resolve_accurately_across_dpi_scales() {
        let work_area = (100, 40, 2020, 1120);
        let logical_cfg = WindowConfig::default()
            .with_size(800, 600)
            .at_logical(50, 60);
        let p_logical = resolve_window_placement(&logical_cfg, work_area, 1.5);
        assert_eq!(p_logical.x, 100 + 75);
        assert_eq!(p_logical.y, 40 + 90);
        assert_eq!(p_logical.width, 1200);
        assert_eq!(p_logical.height, 900);

        let physical_cfg = WindowConfig::default()
            .with_size(800, 600)
            .at_physical(320, 180);
        let p_phys = resolve_window_placement(&physical_cfg, work_area, 1.5);
        assert_eq!(p_phys.x, 320);
        assert_eq!(p_phys.y, 180);
    }

    /// 缩放事件直达应用并立即重建交换链：必须按新分辨率绘制帧，
    /// 而非显示上一帧的拉伸副本。
    ///
    #[test]
    fn a_resize_event_produces_a_swapchain_recreation_immediately() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let out = apply(
            &mut state,
            &PlatformEvent::Resized(Extent::new(1000, 700)),
            now,
        );
        assert_eq!(
            out,
            vec![
                PlatformEvent::Resized(Extent::new(1000, 700)),
                PlatformEvent::RecreateSwapchain(Extent::new(1000, 700)),
            ],
            "the resize must not be swallowed and the chain must follow at once"
        );
    }

    /// 缩放事件立即唤醒帧调度器：新尺寸绝不能干等下一个常规节拍截止时间。
    ///
    #[test]
    fn a_resize_wakes_the_frame_scheduler() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        // 假装片刻前刚刚呈现过一帧。
        state.pacer.on_present(now);
        assert!(
            !state.pacer.should_render(now),
            "the pacer must not be due yet"
        );
        apply(
            &mut state,
            &PlatformEvent::Resized(Extent::new(1000, 700)),
            now,
        );
        assert!(
            state.pacer.should_render(now),
            "a resize must make the next frame due right away"
        );
    }

    #[test]
    fn moved_suppresses_wake_only_when_resize_anchor_is_active() {
        let config = WindowConfig::default();
        let now = Instant::now();

        // 1. 纯标题栏拖拽移动（未触发 WM_SIZING，resize_anchor == NONE）：不应误抑制 Moved 唤醒。
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.on_present(now);
        state.set_modal_resize_active(true);
        state.set_resize_anchor(crate::resize::ResizeAnchor::NONE);
        let out = apply(&mut state, &PlatformEvent::Moved { x: 100, y: 120 }, now);
        assert_eq!(out, vec![PlatformEvent::Moved { x: 100, y: 120 }]);
        assert!(
            state.pacer.should_render(now),
            "Pure title-bar drag-move with ResizeAnchor::NONE must still wake the pacer"
        );

        // 2. WM_SIZING 触发的左/上边缘拖拽缩放（存在活跃 ResizeAnchor）：抑制 Moved 抢先唤醒。
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.on_present(now);
        state.set_resize_anchor(crate::resize::ResizeAnchor::new(true, true));
        let out = apply(&mut state, &PlatformEvent::Moved { x: 96, y: 112 }, now);
        assert_eq!(out, vec![PlatformEvent::Moved { x: 96, y: 112 }]);
        assert!(
            !state.pacer.should_render(now),
            "Moved with active ResizeAnchor must wait for the trailing WM_SIZE"
        );
    }

    /// 仅移动窗口不重建交换链，但必须立即排一帧，让屏幕锚点驱动的后景重新取样。
    #[test]
    fn a_move_wakes_the_frame_scheduler_without_resizing() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        state.pacer.on_present(now);
        assert!(!state.pacer.should_render(now));
        let out = apply(&mut state, &PlatformEvent::Moved { x: 120, y: 80 }, now);
        assert_eq!(out, vec![PlatformEvent::Moved { x: 120, y: 80 }]);
        assert!(state.pacer.should_render(now));
    }

    /// 拖拽风暴以最后一条缩放事件结束。实时模式下每条消息都立即提交尺寸，
    /// 因此轮询只会返回“无需操作”。
    #[test]
    fn a_committed_size_is_not_committed_twice() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let out = apply(
            &mut state,
            &PlatformEvent::Resized(Extent::new(1000, 700)),
            now,
        );
        assert!(
            out.contains(&PlatformEvent::RecreateSwapchain(Extent::new(1000, 700))),
            "the first message must rebuild the chain"
        );

        // 后续不再有事件到达；帧循环改为轮询驱动。
        assert_eq!(
            state.poll_resize(now + std::time::Duration::from_millis(5)),
            None,
            "the size was already committed"
        );
        assert_eq!(
            state.poll_resize(now + std::time::Duration::from_millis(60)),
            None,
            "a committed size is not committed twice"
        );
    }

    /// 呈现策略必须跟随真实设备，而非硬编码回退值：窗口创建早于 Vulkan 设备。
    ///
    #[test]
    fn the_present_policy_follows_the_device_extensions() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        assert_eq!(state.present.sync(), PresentSync::Immediate);

        state.set_present_extensions(&[
            "VK_KHR_swapchain".to_string(),
            "VK_KHR_present_wait".to_string(),
        ]);
        assert_eq!(state.present.sync(), PresentSync::WaitForPresent);
        assert!(state.present.can_wait_for_present());
    }

    /// 输入事件必须直达应用。仅有延迟时钟远远不够：一个首帧冻结、吞掉所有
    /// 点击、滚轮与按键的窗口，表现起来就像彻底损坏的控件。
    ///
    #[test]
    fn input_events_reach_the_application() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let events = [
            PlatformEvent::CursorMoved { x: 10.0, y: 20.0 },
            PlatformEvent::MouseInput {
                state: ButtonState::Pressed,
                button: MouseButton::Left,
            },
            PlatformEvent::MouseWheel {
                delta_x: 0.0,
                delta_y: -1.0,
            },
            PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key: PlatformKey::Character("t".to_string()),
                repeat: false,
                scan_code: 0x14,
                physical_key: Some(PlatformKey::Character("t".to_string())),
            },
        ];
        for event in &events {
            assert_eq!(
                apply(&mut state, event, now),
                vec![event.clone()],
                "{event:?} must be forwarded unchanged"
            );
        }
        state
            .latency
            .on_present(now + std::time::Duration::from_millis(4));
        assert!(state.latency.last().is_some());
    }

    /// 每条输入事件都必须送达应用。
    ///
    /// 引擎依赖这些事件驱动绘制；在此吞掉它们曾导致延迟时钟走时而控件毫无反应，
    /// 修饰键、焦点状态与可见性也一并丢失。
    ///
    #[test]
    fn input_and_wheel_events_are_forwarded_to_the_application() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();

        let events = [
            PlatformEvent::CursorMoved { x: 10.0, y: 20.0 },
            PlatformEvent::MouseWheel {
                delta_x: 0.0,
                delta_y: 40.0,
            },
            PlatformEvent::MouseInput {
                state: ButtonState::Pressed,
                button: MouseButton::Left,
            },
            PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key: PlatformKey::Character("t".to_string()),
                repeat: false,
                scan_code: 0x14,
                physical_key: Some(PlatformKey::Character("t".to_string())),
            },
            PlatformEvent::ModifiersChanged(Modifiers {
                shift: true,
                ..Modifiers::default()
            }),
            PlatformEvent::Focused(false),
            PlatformEvent::VisibilityChanged(false),
        ];
        for event in &events {
            let out = apply(&mut state, event, now);
            assert!(
                out.iter().any(|forwarded| forwarded == event),
                "{event:?} must be forwarded: {out:?}"
            );
        }
        // 修饰键状态同时保存在状态中，使快捷键无需追踪历史事件流即可解析。
        //
        assert!(state.modifiers.shift);
    }

    /// 组合串到达的那一刻即视为输入法持有文本。
    ///
    /// 平台把该标志下发给应用，宿主据此忽略被输入法消耗的物理字符键；
    /// 若只在组合开始（`Enabled`）时置位，空查询下首批组合字符会以普通键入
    /// 抵达应用，并按“非输入法编辑事件”取消组合。
    ///
    #[test]
    fn a_preedit_marks_the_ime_as_owning_text() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("ni".to_string(), Some((2, 2))));
        assert!(ime.enabled, "a preedit means the IME now owns the text");
        assert_eq!(ime.preedit(), "ni");
        assert_eq!(ime.selection, Some((2, 2)));
    }

    /// 连续组合更新只保留最新一份，不会累积。
    #[test]
    fn successive_preedits_keep_only_the_latest_composition() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("n".to_string(), None));
        ime.apply(&ImeEvent::Preedit("ni".to_string(), None));
        ime.apply(&ImeEvent::Preedit("nihao".to_string(), Some((5, 5))));
        assert_eq!(ime.preedit(), "nihao");
        assert_eq!(ime.selection, Some((5, 5)));
        assert!(ime.enabled);
    }

    /// 提交结束组合并释放输入法对文本的持有权。
    #[test]
    fn a_commit_clears_the_composition_and_releases_the_ime() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("ni".to_string(), Some((2, 2))));
        ime.apply(&ImeEvent::Commit("hello".to_string()));
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.selection, None);
        assert!(!ime.enabled, "a commit means the IME no longer owns text");
    }

    /// 输入法关闭后释放文本持有权并清空组合。
    #[test]
    fn disabling_the_ime_clears_the_composition_and_releases_the_text() {
        let mut ime = ImeState::default();
        ime.apply(&ImeEvent::Preedit("ni".to_string(), Some((2, 2))));
        ime.apply(&ImeEvent::Disabled);
        assert!(!ime.enabled);
        assert_eq!(ime.preedit(), "");
        assert_eq!(ime.selection, None);
    }

    /// 组合进行中重复的物理字符键不会清掉组合，也不会释放文本持有权。
    ///
    /// 平台照旧把按键转发给应用，防御交给宿主依据 `ime.enabled` 完成的
    /// “被输入法持有的键不走普通键入”门控。
    ///
    #[test]
    fn repeated_character_keys_during_a_preedit_leave_the_composition_intact() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        apply(
            &mut state,
            &PlatformEvent::Ime(ImeEvent::Preedit("ni".to_string(), None)),
            now,
        );
        assert!(state.ime.enabled);

        assert!(state.ime_preedit_active());
        let repeated = PlatformEvent::KeyInput {
            state: ButtonState::Pressed,
            key: PlatformKey::Character("n".to_string()),
            repeat: true,
            scan_code: 0x31,
            physical_key: Some(PlatformKey::Character("n".to_string())),
        };
        let out = apply(&mut state, &repeated, now);
        assert!(
            out.contains(&repeated),
            "the key must still reach the host, which decides whether it is IME-owned"
        );
        assert!(state.ime.enabled);
        assert_eq!(state.ime.preedit(), "ni");
    }

    #[test]
    fn apply_drives_pacer_and_occlusion_monitor_across_throttle_events() {
        use crate::pacing::{RenderThrottlePolicy, RenderThrottleState};
        use std::time::Duration;

        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.set_throttle_policy(RenderThrottlePolicy {
            active_fps: 120,
            unfocused_idle_fps: Some(10),
            idle_grace_ms: 500,
            suspend_when_occluded: true,
            suspend_when_minimized: true,
        });

        let t0 = Instant::now();
        state.pacer.on_present(t0);

        // 失焦后在宽限期内仍保持 Active，超过宽限期进入 ThrottledFps(10)
        let out = apply(&mut state, &PlatformEvent::Focused(false), t0);
        assert_eq!(out, vec![PlatformEvent::Focused(false)]);
        assert!(!state.focused);
        assert!(!state.occlusion.is_focused());
        assert_eq!(
            state.pacer.throttle_state(t0 + Duration::from_millis(200)),
            RenderThrottleState::Active
        );
        assert_eq!(
            state.pacer.throttle_state(t0 + Duration::from_millis(500)),
            RenderThrottleState::ThrottledFps(10)
        );

        // 遮挡事件使状态机进入 Suspended，不再唤醒
        let t_occ = t0 + Duration::from_millis(600);
        let out = apply(&mut state, &PlatformEvent::Occluded(true), t_occ);
        assert_eq!(out, vec![PlatformEvent::Occluded(true)]);
        assert!(state.occluded);
        assert!(state.occlusion.is_occluded());
        assert_eq!(
            state.pacer.throttle_state(t_occ),
            RenderThrottleState::Suspended
        );
        assert!(!state.pacer.should_render(t_occ));
        assert!(state.pacer.next_wake(t_occ).is_none());

        // 解除遮挡并获得焦点后立即触发首帧
        let t_rec = t_occ + Duration::from_millis(100);
        apply(&mut state, &PlatformEvent::Occluded(false), t_rec);
        apply(&mut state, &PlatformEvent::Focused(true), t_rec);
        assert!(!state.occluded);
        assert!(!state.occlusion.is_occluded());
        assert_eq!(
            state.pacer.throttle_state(t_rec),
            RenderThrottleState::Active
        );
        assert!(state.pacer.should_render(t_rec));

        // 最小化事件同样暂停渲染并在恢复后立刻重绘
        let t_min = t_rec + Duration::from_millis(50);
        state.pacer.on_present(t_min);
        apply(&mut state, &PlatformEvent::Minimized(true), t_min);
        assert!(state.minimized);
        assert!(state.occlusion.is_minimized());
        assert!(!state.pacer.should_render(t_min));
        assert!(state.pacer.next_wake(t_min).is_none());

        let t_res = t_min + Duration::from_millis(50);
        apply(&mut state, &PlatformEvent::Minimized(false), t_res);
        assert!(!state.minimized);
        assert!(!state.occlusion.is_minimized());
        assert!(state.pacer.should_render(t_res));
    }

    #[test]
    fn win32_xbutton_maps_to_back_and_forward_and_passes_through_apply() {
        assert_eq!(MouseButton::from_win32_xbutton(1), MouseButton::Back);
        assert_eq!(MouseButton::from_win32_xbutton(2), MouseButton::Forward);
        assert_eq!(MouseButton::from_win32_xbutton(3), MouseButton::Other(3));

        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let t = Instant::now();
        let down = PlatformEvent::MouseInput {
            state: ButtonState::Pressed,
            button: MouseButton::Back,
        };
        let up = PlatformEvent::MouseInput {
            state: ButtonState::Released,
            button: MouseButton::Forward,
        };
        assert_eq!(apply(&mut state, &down, t), vec![down]);
        assert_eq!(apply(&mut state, &up, t), vec![up]);
    }

    #[test]
    fn ghost_window_physical_position_scales_logical_size_once() {
        let cfg = WindowConfig::default()
            .ghost()
            .with_size(300, 200)
            .at_physical(400, 250);
        let placement = resolve_window_placement(&cfg, (0, 0, 2560, 1400), 1.5);
        assert_eq!(placement.x, 400);
        assert_eq!(placement.y, 250);
        assert_eq!(placement.width, 450);
        assert_eq!(placement.height, 300);
    }

    #[test]
    fn capture_lost_event_forwards_and_requests_immediate_frame() {
        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let t = Instant::now();
        let out = apply(&mut state, &PlatformEvent::CaptureLost, t);
        assert_eq!(out, vec![PlatformEvent::CaptureLost]);
    }

    #[test]
    fn window_icon_validates_and_selects_best_frame() {
        assert!(WindowIconFrame::new(0, 16, Vec::new()).is_none());
        assert!(WindowIconFrame::new(4, 4, vec![0; 10]).is_none());

        let f32 = WindowIconFrame::new(32, 32, vec![255; 32 * 32 * 4]).expect("32x32 frame");
        let f256 = WindowIconFrame::new(256, 256, vec![128; 256 * 256 * 4]).expect("256x256 frame");
        let icon = WindowIcon::from_frames(vec![f256, f32]);
        assert!(!icon.is_empty());
        assert_eq!(icon.best_frame(16).map(|f| f.width), Some(32));
        assert_eq!(icon.best_frame(32).map(|f| f.width), Some(32));
        assert_eq!(icon.best_frame(64).map(|f| f.width), Some(256));
        assert_eq!(icon.best_frame(512).map(|f| f.width), Some(256));

        let cfg = WindowConfig::default().with_window_icon(icon.clone());
        assert_eq!(cfg.window_icon, Some(icon.clone()));
        assert_eq!(cfg.resolved_window_icon(false), Some(&icon));
        assert_eq!(cfg.resolved_window_icon(true), Some(&icon));

        let dark_icon = WindowIcon::from_rgba(32, 32, vec![16; 32 * 32 * 4]).expect("dark 32x32");
        let themed =
            WindowConfig::default().with_themed_window_icon(icon.clone(), dark_icon.clone());
        assert_eq!(themed.resolved_window_icon(false), Some(&icon));
        assert_eq!(themed.resolved_window_icon(true), Some(&dark_icon));
    }

    #[test]
    fn window_corner_preference_and_borderless_shadow_defaults_and_builders() {
        assert_eq!(
            WindowCornerPreference::default(),
            WindowCornerPreference::Default
        );
        assert_eq!(
            WindowCornerPreference::Default.dwm_corner_preference_raw(),
            0
        );
        assert_eq!(
            WindowCornerPreference::DoNotRound.dwm_corner_preference_raw(),
            1
        );
        assert_eq!(WindowCornerPreference::Round.dwm_corner_preference_raw(), 2);
        assert_eq!(
            WindowCornerPreference::RoundSmall.dwm_corner_preference_raw(),
            3
        );

        let default_cfg = WindowConfig::default();
        assert_eq!(
            default_cfg.corner_preference,
            WindowCornerPreference::Default
        );
        assert!(default_cfg.borderless_shadow);

        let custom = WindowConfig::default()
            .with_corner_preference(WindowCornerPreference::RoundSmall)
            .with_borderless_shadow(false);
        assert_eq!(custom.corner_preference, WindowCornerPreference::RoundSmall);
        assert!(!custom.borderless_shadow);

        let ghost = WindowConfig::default().ghost();
        assert_eq!(ghost.corner_preference, WindowCornerPreference::DoNotRound);
        assert!(!ghost.borderless_shadow);

        let ghost_purpose = WindowConfig::default().ghost_with_purpose(GhostPurpose::DragProxy);
        assert_eq!(
            ghost_purpose.corner_preference,
            WindowCornerPreference::DoNotRound
        );
        assert!(!ghost_purpose.borderless_shadow);
        assert!(!ghost.enable_file_drop);
        assert!(!ghost_purpose.enable_file_drop);
    }

    #[test]
    fn window_config_file_drop_and_a11y_flags_default_enabled_and_support_explicit_toggle() {
        let default_cfg = WindowConfig::default();
        assert!(default_cfg.enable_file_drop);
        assert!(default_cfg.enable_a11y);
        assert!(default_cfg.decorations);

        let toggled = WindowConfig::default()
            .with_file_drop(false)
            .with_a11y(false);
        assert!(!toggled.enable_file_drop);
        assert!(!toggled.enable_a11y);

        let reenabled = toggled.with_file_drop(true).with_a11y(true);
        assert!(reenabled.enable_file_drop);
        assert!(reenabled.enable_a11y);
    }

    #[test]
    fn window_region_rect_defaults_constructors_and_empty_boundaries() {
        let default_rect = WindowRegionRect::default();
        assert_eq!(default_rect, WindowRegionRect::new(0, 0, 0, 0));
        assert!(default_rect.is_empty());

        // 零宽、零高与双零均视为退化空矩形。
        assert!(WindowRegionRect::new(10, 20, 0, 100).is_empty());
        assert!(WindowRegionRect::new(10, 20, 100, 0).is_empty());
        assert!(WindowRegionRect::new(-50, -30, 0, 0).is_empty());

        // 最小有效矩形与负坐标/极值边界矩形均非空。
        let unit = WindowRegionRect::new(0, 0, 1, 1);
        assert!(!unit.is_empty());
        assert_eq!(unit.x, 0);
        assert_eq!(unit.y, 0);
        assert_eq!(unit.width, 1);
        assert_eq!(unit.height, 1);

        let negative_origin = WindowRegionRect::new(-120, -48, 320, 180);
        assert!(!negative_origin.is_empty());
        let copied = negative_origin;
        assert_eq!(copied, negative_origin);

        let extreme = WindowRegionRect::new(i32::MIN, i32::MAX, u32::MAX, 1);
        assert!(!extreme.is_empty());
        assert_eq!(extreme.x, i32::MIN);
        assert_eq!(extreme.y, i32::MAX);
        assert_eq!(extreme.width, u32::MAX);
        assert_eq!(extreme.height, 1);
    }

    #[test]
    fn window_region_point_and_shape_degenerate_vs_valid_partitions() {
        assert_eq!(WindowRegionPoint::default(), WindowRegionPoint::new(0, 0));
        let extreme_pt = WindowRegionPoint::new(i32::MIN, i32::MAX);
        assert_eq!(extreme_pt.x, i32::MIN);
        assert_eq!(extreme_pt.y, i32::MAX);

        // 矩形图形等价类：退化空矩形 vs 有效矩形。
        assert!(WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 10)).is_empty());
        assert!(WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 10, 0)).is_empty());
        assert!(!WindowRegionShape::Rect(WindowRegionRect::new(-8, 4, 24, 16)).is_empty());

        // 多边形顶点数边界：0、1、2 个顶点退化；3 个及以上有效。
        assert!(WindowRegionShape::Polygon(Vec::new()).is_empty());
        assert!(WindowRegionShape::Polygon(vec![WindowRegionPoint::new(0, 0)]).is_empty());
        assert!(
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(100, 0),
            ])
            .is_empty()
        );

        let triangle = WindowRegionShape::Polygon(vec![
            WindowRegionPoint::new(0, 0),
            WindowRegionPoint::new(80, 0),
            WindowRegionPoint::new(40, 60),
        ]);
        assert!(!triangle.is_empty());

        let pentagon = WindowRegionShape::Polygon(vec![
            WindowRegionPoint::new(-20, 0),
            WindowRegionPoint::new(40, -10),
            WindowRegionPoint::new(90, 30),
            WindowRegionPoint::new(60, 100),
            WindowRegionPoint::new(-10, 80),
        ]);
        assert!(!pentagon.is_empty());
    }

    #[test]
    fn window_region_builders_and_empty_aggregation_rules() {
        let default_region = WindowRegion::default();
        assert!(default_region.shapes.is_empty());
        assert!(default_region.is_empty());

        let empty_from_rects = WindowRegion::from_rects([]);
        assert!(empty_from_rects.is_empty());

        // 全部为退化矩形时保留输入列表但整体判定为空。
        let all_degenerate_rects = WindowRegion::from_rects([
            WindowRegionRect::new(0, 0, 0, 0),
            WindowRegionRect::new(10, 20, 0, 50),
            WindowRegionRect::new(10, 20, 50, 0),
        ]);
        assert_eq!(all_degenerate_rects.shapes.len(), 3);
        assert!(all_degenerate_rects.is_empty());

        // 混合退化与有效矩形时整体非空，并保持顺序。
        let mixed_rects = WindowRegion::from_rects([
            WindowRegionRect::new(0, 0, 0, 20),
            WindowRegionRect::new(16, 24, 200, 120),
            WindowRegionRect::new(40, 60, 100, 0),
        ]);
        assert!(!mixed_rects.is_empty());
        assert_eq!(
            mixed_rects.shapes,
            vec![
                WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 20)),
                WindowRegionShape::Rect(WindowRegionRect::new(16, 24, 200, 120)),
                WindowRegionShape::Rect(WindowRegionRect::new(40, 60, 100, 0)),
            ]
        );

        // 全退化混合图形列表（空矩形 + 0/1/2 顶点多边形）整体为空。
        let all_degenerate_shapes = WindowRegion::from_shapes([
            WindowRegionShape::Rect(WindowRegionRect::new(5, 5, 0, 10)),
            WindowRegionShape::Polygon(Vec::new()),
            WindowRegionShape::Polygon(vec![WindowRegionPoint::new(1, 2)]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(10, 10),
            ]),
        ]);
        assert_eq!(all_degenerate_shapes.shapes.len(), 4);
        assert!(all_degenerate_shapes.is_empty());

        // 混合退化图形与有效多边形时整体非空。
        let mixed_shapes = WindowRegion::from_shapes(vec![
            WindowRegionShape::Rect(WindowRegionRect::new(0, 0, 0, 0)),
            WindowRegionShape::Polygon(vec![WindowRegionPoint::new(1, 1)]),
            WindowRegionShape::Polygon(vec![
                WindowRegionPoint::new(0, 0),
                WindowRegionPoint::new(100, 0),
                WindowRegionPoint::new(50, 80),
            ]),
        ]);
        assert!(!mixed_shapes.is_empty());
        assert_eq!(mixed_shapes.shapes.len(), 3);
    }

    #[test]
    fn apply_forwards_accent_transparency_and_wallpaper_events() {
        let cfg = WindowConfig::default();
        let mut state = PlatformState::new(
            &cfg,
            Extent::new(800, 600),
            PresentWaitPolicy::from_extensions(&[]),
        );
        let now = Instant::now();
        let accent = PlatformEvent::SystemAccentChanged {
            color: [0x00, 0x78, 0xD4, 0xFF],
        };
        assert_eq!(apply(&mut state, &accent, now), vec![accent]);

        let trans = PlatformEvent::TransparencyChanged { enabled: false };
        assert_eq!(apply(&mut state, &trans, now), vec![trans]);

        let wall = PlatformEvent::WallpaperChanged;
        assert_eq!(apply(&mut state, &wall, now), vec![wall]);

        let locale_fmt = PlatformEvent::LocaleFormatChanged;
        assert_eq!(apply(&mut state, &locale_fmt, now), vec![locale_fmt]);
    }

    #[test]
    fn interactive_boost_excludes_plain_hover_and_tracks_active_inputs() {
        let config = WindowConfig::default();
        let mut state = PlatformState::new(
            &config,
            Extent::new(1280, 800),
            PresentWaitPolicy::from_extensions(&[]),
        );
        state.pacer.set_display_refresh_hz(60.0);
        state.pacer.set_animating(false);
        let t0 = Instant::now();
        state.pacer.on_present(t0);

        // 1. 普通无按键悬停不触发交互加速，也不置位 pending_frame
        let t_hover = t0 + std::time::Duration::from_millis(2);
        let _ = apply(
            &mut state,
            &PlatformEvent::CursorMoved { x: 100.0, y: 80.0 },
            t_hover,
        );
        assert!(!state.pacer.is_interactive_boost_active(t_hover));
        assert!(!state.pacer.pending_frame());
        assert!(!state.pacer.should_render(t_hover));

        // 2. 鼠标点击进入默认 Unlimited 交互加速，立即允许出帧
        let t_down = t0 + std::time::Duration::from_millis(3);
        let _ = apply(
            &mut state,
            &PlatformEvent::MouseInput {
                state: ButtonState::Pressed,
                button: MouseButton::Left,
            },
            t_down,
        );
        assert!(state.has_pressed_mouse_button());
        assert!(state.pacer.is_interactive_boost_active(t_down));
        assert!(state.pacer.pending_frame());
        assert_eq!(state.pacer.effective_cap_hz(t_down), None);
        assert!(state.pacer.should_render(t_down));

        // 3. 按键按下期间拖拽移动持续维持无上限交互加速
        let t_drag = t_down + std::time::Duration::from_millis(100);
        let _ = apply(
            &mut state,
            &PlatformEvent::CursorMoved { x: 150.0, y: 90.0 },
            t_drag,
        );
        assert!(state.pacer.is_interactive_boost_active(t_drag));
        assert_eq!(state.pacer.effective_cap_hz(t_drag), None);

        // 4. 松开按键并等待 150 ms 短尾过期后恢复常规 60 Hz，无动画无挂起帧维持 0-FPS 休眠
        let t_up = t_drag + std::time::Duration::from_millis(10);
        let _ = apply(
            &mut state,
            &PlatformEvent::MouseInput {
                state: ButtonState::Released,
                button: MouseButton::Left,
            },
            t_up,
        );
        assert!(!state.has_pressed_mouse_button());
        state.pacer.on_present(t_up);
        let t_settled = t_up + std::time::Duration::from_millis(160);
        assert!(!state.pacer.is_interactive_boost_active(t_settled));
        assert_eq!(state.pacer.effective_cap_hz(t_settled), Some(60.0));
        assert!(state.pacer.next_deadline(t_settled).is_none());

        // 5. 指针捕获期间即使无按键也进入交互加速
        state.set_pointer_captured(true);
        let _ = apply(
            &mut state,
            &PlatformEvent::CursorMoved { x: 200.0, y: 120.0 },
            t_settled,
        );
        assert!(state.pacer.is_interactive_boost_active(t_settled));
        let _ = apply(&mut state, &PlatformEvent::CaptureLost, t_settled);
        assert!(!state.pointer_captured);

        // 6. 滚轮、PointerRaw 与键盘输入（含长按 repeat == true 与松键）均自动进入交互加速
        let t_wheel = t_settled + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_wheel));
        let _ = apply(
            &mut state,
            &PlatformEvent::MouseWheel {
                delta_x: 0.0,
                delta_y: 1.0,
            },
            t_wheel,
        );
        assert!(state.pacer.is_interactive_boost_active(t_wheel));

        let t_raw = t_wheel + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_raw));
        let _ = apply(
            &mut state,
            &PlatformEvent::PointerRaw { dx: 4.0, dy: -2.0 },
            t_raw,
        );
        assert!(state.pacer.is_interactive_boost_active(t_raw));

        let t_key_repeat = t_raw + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_key_repeat));
        let _ = apply(
            &mut state,
            &PlatformEvent::KeyInput {
                state: ButtonState::Pressed,
                key: PlatformKey::Character("a".to_string()),
                repeat: true,
                scan_code: 0x1e,
                physical_key: None,
            },
            t_key_repeat,
        );
        assert!(
            state.pacer.is_interactive_boost_active(t_key_repeat),
            "key repeat must trigger interactive boost"
        );

        let t_key_release = t_key_repeat + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_key_release));
        let _ = apply(
            &mut state,
            &PlatformEvent::KeyInput {
                state: ButtonState::Released,
                key: PlatformKey::Character("a".to_string()),
                repeat: false,
                scan_code: 0x1e,
                physical_key: None,
            },
            t_key_release,
        );
        assert!(state.pacer.is_interactive_boost_active(t_key_release));

        // 7. 文件拖放悬停与放下自动进入交互加速并原样透传
        let t_file_hover = t_key_release + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_file_hover));
        let hover_ev = PlatformEvent::FileHover(PlatformFileDropEvent::new(
            Vec::new(),
            Some((120.0, 90.0)),
            Modifiers::default(),
        ));
        assert_eq!(apply(&mut state, &hover_ev, t_file_hover), vec![hover_ev]);
        assert!(state.pacer.is_interactive_boost_active(t_file_hover));
        assert!(state.pacer.pending_frame());

        let t_file_drop = t_file_hover + std::time::Duration::from_millis(200);
        assert!(!state.pacer.is_interactive_boost_active(t_file_drop));
        let drop_ev = PlatformEvent::FileDrop(PlatformFileDropEvent::new(
            vec![std::path::PathBuf::from("sample.png")],
            Some((120.0, 90.0)),
            Modifiers::default(),
        ));
        assert_eq!(apply(&mut state, &drop_ev, t_file_drop), vec![drop_ev]);
        assert!(state.pacer.is_interactive_boost_active(t_file_drop));
        assert!(state.pacer.pending_frame());
    }

    #[test]
    fn scale_factor_changed_sanitizes_non_finite_and_non_positive_values() {
        let now = Instant::now();
        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::default(),
        );
        let ok = apply(&mut state, &PlatformEvent::ScaleFactorChanged(1.5), now);
        assert_eq!(ok, vec![PlatformEvent::ScaleFactorChanged(1.5)]);
        assert!((state.scale_factor - 1.5).abs() < 1e-6);

        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -2.0] {
            let out = apply(&mut state, &PlatformEvent::ScaleFactorChanged(invalid), now);
            assert_eq!(out, vec![PlatformEvent::ScaleFactorChanged(1.5)]);
            assert!((state.scale_factor - 1.5).abs() < 1e-6);
        }
    }

    #[test]
    fn resolve_window_placement_saturates_extreme_work_area_without_overflow() {
        let cfg = WindowConfig {
            width: 800,
            height: 600,
            position: WindowPosition::CenterPrimary,
            ..Default::default()
        };
        let placement =
            resolve_window_placement(&cfg, (i32::MIN, i32::MIN, i32::MAX, i32::MAX), f64::NAN);
        assert_eq!(placement.width, 800);
        assert_eq!(placement.height, 600);
    }

    #[test]
    fn platform_state_surface_exposed_is_one_shot() {
        let mut state = PlatformState::new(
            &WindowConfig::default(),
            Extent::new(800, 600),
            PresentWaitPolicy::default(),
        );
        assert!(!state.take_surface_exposed());
        state.mark_surface_exposed();
        assert!(state.take_surface_exposed());
        assert!(!state.take_surface_exposed());
    }
}
