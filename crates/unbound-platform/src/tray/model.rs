//! 托管系统托盘核心领域模型、图标格式转换与无锁心跳状态机。

use std::sync::Arc;

use super::menu::TrayMenuModel;
use crate::ScreenRect;
use crate::heartbeat::{MainLoopHeartbeatSnapshot, MainLoopPhase};

/// 默认主线程心跳停滞判定阈值（毫秒）。
pub const DEFAULT_HEARTBEAT_TIMEOUT_MS: u64 = 3_000;

/// 默认自定义托盘菜单认领超时时间（毫秒）。
pub const DEFAULT_CUSTOM_MENU_TIMEOUT_MS: u64 = 200;

/// 无需经过 GUI 主线程即可同步执行的托盘急救回调。
pub type RescueCallback = Arc<dyn Fn() + Send + Sync + 'static>;

/// 托盘后端向宿主事件循环发送唤醒信号的跨线程回调。
pub type TrayWaker = Arc<dyn Fn() + Send + Sync + 'static>;

/// 托管系统托盘实例唯一标识。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrayId(pub u64);

impl TrayId {
    /// 构造托盘实例标识。
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层无符号整数标识。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<u64> for TrayId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

/// 托盘菜单命令项标识。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrayMenuId(pub u32);

impl TrayMenuId {
    /// 构造托盘菜单项标识。
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// 返回底层无符号整数标识。
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

impl From<u32> for TrayMenuId {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

/// 托盘自定义菜单弹出的单调递增认领票据标识。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrayMenuRequestId(pub u64);

impl TrayMenuRequestId {
    /// 构造自定义菜单认领票据标识。
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// 返回底层无符号整数标识。
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<u64> for TrayMenuRequestId {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

/// 托盘图标运行态（对齐 StatusNotifierItem 状态语义）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayStatus {
    /// 常规激活可见状态。
    #[default]
    Active,
    /// 被动静默状态（宿主面板可按策略折叠隐藏）。
    Passive,
    /// 需要用户注意的高亮状态。
    NeedsAttention,
}

/// 单帧未预乘 RGBA8 托盘图标像素数据。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayRgbaFrame {
    /// 像素宽度。
    pub width: u32,
    /// 像素高度。
    pub height: u32,
    /// 行优先 RGBA8 字节序列，长度须等于 `width * height * 4`。
    pub rgba: Vec<u8>,
}

impl TrayRgbaFrame {
    /// 构造单帧 RGBA8 像素数据。
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba,
        }
    }

    /// 校验宽高非零且字节缓冲长度与像素尺寸严格匹配。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.width == 0 || self.height == 0 {
            return false;
        }
        let Some(expected) = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
        else {
            return false;
        };
        self.rgba.len() == expected
    }
}

/// 将 RGBA8 像素序列转换为大端序 ARGB32 字节序列（供 Linux SNI `IconPixmap` 使用）。
///
/// 若输入长度不是 4 字节的整数倍，尾部不足一个像素的残留字节会被安全忽略。
#[must_use]
pub fn rgba_to_argb32_be(rgba: &[u8]) -> Vec<u8> {
    let pixel_count = rgba.len() / 4;
    let mut out = Vec::with_capacity(pixel_count * 4);
    for px in rgba.chunks_exact(4) {
        out.push(px[3]);
        out.push(px[0]);
        out.push(px[1]);
        out.push(px[2]);
    }
    out
}

/// 从多 DPI 帧集合中为目标像素尺寸挑选最匹配的有效帧。
///
/// 优先选择最大边不小于 `target_px` 且最接近 `target_px` 的有效帧；
/// 若所有有效帧均小于 `target_px`，则退回分辨率最高的有效帧。
#[must_use]
pub fn select_best_frame(frames: &[TrayRgbaFrame], target_px: u32) -> Option<&TrayRgbaFrame> {
    let mut best_ge: Option<(&TrayRgbaFrame, u32)> = None;
    let mut best_lt: Option<(&TrayRgbaFrame, u32)> = None;

    for frame in frames.iter().filter(|f| f.is_valid()) {
        let edge = frame.width.max(frame.height);
        if edge >= target_px {
            let delta = edge - target_px;
            let replace = best_ge.is_none_or(|(_, best_delta)| delta < best_delta);
            if replace {
                best_ge = Some((frame, delta));
            }
        } else {
            let replace = best_lt.is_none_or(|(_, best_edge)| edge > best_edge);
            if replace {
                best_lt = Some((frame, edge));
            }
        }
    }

    best_ge.map(|(f, _)| f).or_else(|| best_lt.map(|(f, _)| f))
}

/// 跨平台托盘图标来源描述。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TrayIconSource {
    /// 使用当前可执行文件或平台默认应用图标。
    #[default]
    AppDefault,
    /// 使用桌面环境图标主题名称（预留 `is_template` 单色模板标记）。
    ThemeName {
        /// 主题图标名称。
        name: String,
        /// 是否按单色模板图标着重渲染（预留 macOS 等平台语义）。
        is_template: bool,
    },
    /// 使用一组多 DPI RGBA8 位图帧（预留 `is_template` 单色模板标记）。
    Rgba {
        /// 多分辨率候选帧列表。
        frames: Vec<TrayRgbaFrame>,
        /// 是否按单色模板图标渲染。
        is_template: bool,
    },
}

impl TrayIconSource {
    /// 构造默认应用图标来源。
    #[must_use]
    pub const fn app_default() -> Self {
        Self::AppDefault
    }

    /// 构造主题图标名称来源（默认非模板）。
    #[must_use]
    pub fn theme_name(name: impl Into<String>) -> Self {
        Self::ThemeName {
            name: name.into(),
            is_template: false,
        }
    }

    /// 构造多帧 RGBA8 位图图标来源（默认非模板）。
    #[must_use]
    pub fn rgba(frames: Vec<TrayRgbaFrame>) -> Self {
        Self::Rgba {
            frames,
            is_template: false,
        }
    }

    /// 构造单帧 RGBA8 位图图标来源（默认非模板）。
    #[must_use]
    pub fn single_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        Self::Rgba {
            frames: vec![TrayRgbaFrame::new(width, height, rgba)],
            is_template: false,
        }
    }

    /// 设置单色模板图标标记（对 `AppDefault` 保持不变）。
    #[must_use]
    pub fn with_template(self, is_template: bool) -> Self {
        match self {
            Self::AppDefault => Self::AppDefault,
            Self::ThemeName { name, .. } => Self::ThemeName { name, is_template },
            Self::Rgba { frames, .. } => Self::Rgba {
                frames,
                is_template,
            },
        }
    }

    /// 返回当前图标来源是否声明为单色模板图标。
    #[must_use]
    pub const fn is_template(&self) -> bool {
        match self {
            Self::AppDefault => false,
            Self::ThemeName { is_template, .. } | Self::Rgba { is_template, .. } => *is_template,
        }
    }

    /// 校验图标来源是否有效。
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self {
            Self::AppDefault => true,
            Self::ThemeName { name, .. } => !name.trim().is_empty(),
            Self::Rgba { frames, .. } => {
                !frames.is_empty() && frames.iter().all(TrayRgbaFrame::is_valid)
            }
        }
    }
}

/// 托盘左键点击触发策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayActivationPolicy {
    /// 左键触发主激活事件、右键弹出上下文菜单（受限宿主自动降级为菜单）。
    #[default]
    LeftActivateRightMenu,
    /// 任意主点击统一弹出上下文菜单。
    MenuOnly,
}

/// 根据触发策略与宿主能力诚实解析主点击应派发的托盘事件。
///
/// 在 GNOME AppIndicator 等不支持独立左键激活的受限宿主环境下，
/// 诚实降级为 [`TrayEvent::ContextMenuRequested`]，绝不伪造双击事件。
#[must_use]
pub const fn resolve_activation_event(
    id: TrayId,
    policy: TrayActivationPolicy,
    host_supports_separate_activate: bool,
) -> TrayEvent {
    match (policy, host_supports_separate_activate) {
        (TrayActivationPolicy::LeftActivateRightMenu, true) => TrayEvent::Activated { id },
        (TrayActivationPolicy::MenuOnly, _)
        | (TrayActivationPolicy::LeftActivateRightMenu, false) => {
            TrayEvent::ContextMenuRequested { id }
        }
    }
}

/// 托盘上下文菜单呈现策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayMenuPresentationPolicy {
    /// 优先请求宿主渲染自定义菜单，超时、退票或宿主不支持时回退原生菜单。
    #[default]
    CustomWithNativeFallback,
    /// 始终直接使用平台原生菜单，跳过自定义菜单认领流程。
    NativeOnly,
}

/// 根据配置策略与后端能力诚实解析实际生效的托盘菜单呈现策略。
///
/// 当后端不支持自定义菜单时自动降级为 [`TrayMenuPresentationPolicy::NativeOnly`]。
#[must_use]
pub const fn resolve_menu_presentation_policy(
    policy: TrayMenuPresentationPolicy,
    supports_custom_menu: bool,
) -> TrayMenuPresentationPolicy {
    match (policy, supports_custom_menu) {
        (TrayMenuPresentationPolicy::CustomWithNativeFallback, true) => {
            TrayMenuPresentationPolicy::CustomWithNativeFallback
        }
        (TrayMenuPresentationPolicy::NativeOnly, _)
        | (TrayMenuPresentationPolicy::CustomWithNativeFallback, false) => {
            TrayMenuPresentationPolicy::NativeOnly
        }
    }
}

/// 托盘自定义菜单弹出定位所需的锚点与显示器几何信息。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TrayMenuAnchor {
    /// 托盘图标在虚拟桌面坐标系中的物理像素矩形（若平台可查询）。
    pub icon_rect: Option<ScreenRect>,
    /// 触发上下文菜单时光标的屏幕物理像素坐标 `(x, y)`。
    pub cursor_pos: (i32, i32),
    /// 图标或光标所在显示器的可用工作区物理像素矩形。
    pub work_area: Option<ScreenRect>,
    /// 目标显示器的 DPI 缩放因子（默认 `1.0`）。
    pub scale_factor: f32,
}

impl Default for TrayMenuAnchor {
    fn default() -> Self {
        Self {
            icon_rect: None,
            cursor_pos: (0, 0),
            work_area: None,
            scale_factor: 1.0,
        }
    }
}

impl TrayMenuAnchor {
    /// 以给定光标屏幕坐标构造默认锚点信息。
    #[must_use]
    pub const fn new(cursor_pos: (i32, i32)) -> Self {
        Self {
            icon_rect: None,
            cursor_pos,
            work_area: None,
            scale_factor: 1.0,
        }
    }

    /// 设置托盘图标物理像素矩形。
    #[must_use]
    pub const fn with_icon_rect(mut self, icon_rect: ScreenRect) -> Self {
        self.icon_rect = Some(icon_rect);
        self
    }

    /// 设置光标物理像素坐标。
    #[must_use]
    pub const fn with_cursor_pos(mut self, cursor_pos: (i32, i32)) -> Self {
        self.cursor_pos = cursor_pos;
        self
    }

    /// 设置目标显示器工作区物理像素矩形。
    #[must_use]
    pub const fn with_work_area(mut self, work_area: ScreenRect) -> Self {
        self.work_area = Some(work_area);
        self
    }

    /// 设置目标显示器 DPI 缩放因子。
    #[must_use]
    pub const fn with_scale_factor(mut self, scale_factor: f32) -> Self {
        self.scale_factor = scale_factor;
        self
    }
}

/// 托盘后端发往宿主主循环的自定义上下文菜单弹出请求。
#[derive(Clone, Debug, PartialEq)]
pub struct TrayCustomMenuRequest {
    /// 触发请求的托盘实例标识。
    pub tray_id: TrayId,
    /// 本次弹出对应的单调递增认领票据标识。
    pub request_id: TrayMenuRequestId,
    /// 菜单弹出定位锚点与显示器几何信息。
    pub anchor: TrayMenuAnchor,
    /// 触发瞬间快照的声明式常规菜单模型。
    pub menu: TrayMenuModel,
    /// 触发瞬间快照的托盘外观主题模式。
    pub theme: TrayThemeMode,
}

/// 托盘自定义菜单认领票据状态。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayMenuClaimState {
    /// 当前无活跃或终态票据。
    #[default]
    Idle,
    /// 已签发票据并等待宿主认领、退票或超时回退。
    Pending {
        /// 待认领票据标识。
        request_id: TrayMenuRequestId,
        /// 超时回退截止单调时钟时间戳（毫秒）。
        deadline_ms: u64,
    },
    /// 指定票据已被宿主成功认领并由自定义菜单接管。
    ClaimedByCustom(TrayMenuRequestId),
    /// 指定票据已退票或超时并回退至原生菜单。
    FallbackToNative(TrayMenuRequestId),
}

/// 单调递增票据认领状态机（防止并发双弹窗与旧票据重放）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TrayMenuClaimTracker {
    next_id: u64,
    state: TrayMenuClaimState,
}

impl Default for TrayMenuClaimTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl TrayMenuClaimTracker {
    /// 创建初始处于 [`TrayMenuClaimState::Idle`] 的票据认领状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next_id: 1,
            state: TrayMenuClaimState::Idle,
        }
    }

    /// 签发新的单调递增认领票据，并立即覆盖作废任何旧票据。
    pub fn begin_request(&mut self, now_ms: u64, timeout_ms: u64) -> TrayMenuRequestId {
        let request_id = TrayMenuRequestId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let deadline_ms = now_ms.saturating_add(timeout_ms);
        self.state = TrayMenuClaimState::Pending {
            request_id,
            deadline_ms,
        };
        request_id
    }

    /// 尝试认领指定票据；仅当当前处于匹配的 `Pending` 状态时转为 `ClaimedByCustom`。
    pub fn claim(&mut self, request_id: TrayMenuRequestId) -> bool {
        if matches!(
            self.state,
            TrayMenuClaimState::Pending {
                request_id: current,
                ..
            } if current == request_id
        ) {
            self.state = TrayMenuClaimState::ClaimedByCustom(request_id);
            true
        } else {
            false
        }
    }

    /// 主动退回指定票据；仅当当前处于匹配的 `Pending` 状态时转为 `FallbackToNative`。
    pub fn reject(&mut self, request_id: TrayMenuRequestId) -> bool {
        if matches!(
            self.state,
            TrayMenuClaimState::Pending {
                request_id: current,
                ..
            } if current == request_id
        ) {
            self.state = TrayMenuClaimState::FallbackToNative(request_id);
            true
        } else {
            false
        }
    }

    /// 若指定票据当前仍为 `Pending` 且已到达截止时间，则转为 `FallbackToNative` 并返回 `true`。
    pub fn expire_if_due(&mut self, request_id: TrayMenuRequestId, now_ms: u64) -> bool {
        if let TrayMenuClaimState::Pending {
            request_id: current,
            deadline_ms,
        } = self.state
        {
            if current == request_id && now_ms >= deadline_ms {
                self.state = TrayMenuClaimState::FallbackToNative(request_id);
                return true;
            }
        }
        false
    }

    /// 若当前任意 `Pending` 票据已到达截止时间，则转为 `FallbackToNative` 并返回该票据标识。
    pub fn expire_any_due(&mut self, now_ms: u64) -> Option<TrayMenuRequestId> {
        if let TrayMenuClaimState::Pending {
            request_id,
            deadline_ms,
        } = self.state
        {
            if now_ms >= deadline_ms {
                self.state = TrayMenuClaimState::FallbackToNative(request_id);
                return Some(request_id);
            }
        }
        None
    }

    /// 取消当前待认领票据并重置为 [`TrayMenuClaimState::Idle`]。
    pub fn cancel_pending(&mut self) {
        if matches!(self.state, TrayMenuClaimState::Pending { .. }) {
            self.state = TrayMenuClaimState::Idle;
        }
    }

    /// 返回当前票据认领状态。
    #[must_use]
    pub const fn state(&self) -> TrayMenuClaimState {
        self.state
    }

    /// 返回当前处于 `Pending` 状态的票据标识（若存在）。
    #[must_use]
    pub const fn pending_request_id(&self) -> Option<TrayMenuRequestId> {
        match self.state {
            TrayMenuClaimState::Pending { request_id, .. } => Some(request_id),
            TrayMenuClaimState::Idle
            | TrayMenuClaimState::ClaimedByCustom(_)
            | TrayMenuClaimState::FallbackToNative(_) => None,
        }
    }
}

/// 托盘上下文菜单触发时的分流决策类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayMenuDispatchKind {
    /// 主线程心跳停滞且急救菜单非空：0ms 短路直弹原生急救菜单。
    ImmediateNativeRescue,
    /// 常规菜单非空且有效策略为 `NativeOnly`：直接弹出原生常规菜单。
    ImmediateNativeNormal,
    /// 常规菜单非空且有效策略为 `CustomWithNativeFallback`：签发票据请求自定义菜单。
    RequestCustom,
    /// 无可展示菜单项，跳过弹出。
    Empty,
}

/// 根据心跳停滞态、菜单呈现策略、后端能力与菜单判空结果决策上下文菜单分流路径。
///
/// 心跳停滞且急救菜单非空时直接 0ms 返回 [`TrayMenuDispatchKind::ImmediateNativeRescue`]；
/// 否则若常规菜单为空返回 [`TrayMenuDispatchKind::Empty`]，
/// 非空时按有效策略返回 [`TrayMenuDispatchKind::RequestCustom`] 或 [`TrayMenuDispatchKind::ImmediateNativeNormal`]。
#[must_use]
pub const fn decide_menu_dispatch(
    stalled: bool,
    policy: TrayMenuPresentationPolicy,
    supports_custom_menu: bool,
    normal_menu_empty: bool,
    rescue_menu_empty: bool,
) -> TrayMenuDispatchKind {
    if stalled && !rescue_menu_empty {
        return TrayMenuDispatchKind::ImmediateNativeRescue;
    }
    if normal_menu_empty {
        return TrayMenuDispatchKind::Empty;
    }
    match resolve_menu_presentation_policy(policy, supports_custom_menu) {
        TrayMenuPresentationPolicy::CustomWithNativeFallback => TrayMenuDispatchKind::RequestCustom,
        TrayMenuPresentationPolicy::NativeOnly => TrayMenuDispatchKind::ImmediateNativeNormal,
    }
}

/// 托盘原生菜单与图标外观主题模式。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum TrayThemeMode {
    /// 跟随操作系统明暗主题。
    #[default]
    System,
    /// 强制浅色外观。
    Light,
    /// 强制深色外观。
    Dark,
    /// 强制高对比度外观。
    HighContrast,
}

/// 跨平台系统托盘交互与生命周期事件。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrayEvent {
    /// 用户主点击激活托盘图标（如左键单击切换主窗显隐）。
    Activated {
        /// 触发事件的托盘实例标识。
        id: TrayId,
    },
    /// 用户辅助点击激活托盘图标（如中键单击）。
    SecondaryActivated {
        /// 触发事件的托盘实例标识。
        id: TrayId,
    },
    /// 用户双击托盘图标（仅在原生支持双击语义的平台上触发）。
    DoubleClicked {
        /// 触发事件的托盘实例标识。
        id: TrayId,
    },
    /// 用户请求弹出上下文菜单，或在受限宿主环境下主点击诚实降级为菜单请求。
    ContextMenuRequested {
        /// 触发事件的托盘实例标识。
        id: TrayId,
    },
    /// 用户选中了常规托盘菜单项（未命中同步急救回调）。
    MenuCommand {
        /// 触发事件的托盘实例标识。
        id: TrayId,
        /// 被选中的菜单命令标识。
        menu_id: TrayMenuId,
    },
    /// 桌面面板或任务栏重启后托盘图标已自动重新挂载。
    Reattached {
        /// 重新挂载成功的托盘实例标识。
        id: TrayId,
    },
}

impl TrayEvent {
    /// 返回产生该事件的托盘实例标识。
    #[must_use]
    pub const fn tray_id(&self) -> TrayId {
        match *self {
            Self::Activated { id }
            | Self::SecondaryActivated { id }
            | Self::DoubleClicked { id }
            | Self::ContextMenuRequested { id }
            | Self::MenuCommand { id, .. }
            | Self::Reattached { id } => id,
        }
    }
}

/// 创建托管系统托盘实例的完整初始配置。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayConfig {
    /// 鼠标悬停提示文案。
    pub tooltip: String,
    /// 托盘图标来源。
    pub icon: TrayIconSource,
    /// 初始托盘状态。
    pub status: TrayStatus,
    /// 初始可见性。
    pub visible: bool,
    /// 常规声明式菜单树。
    pub menu: TrayMenuModel,
    /// 主线程心跳停滞时切换展示的急救菜单树。
    pub rescue_menu: TrayMenuModel,
    /// 左键触发策略。
    pub activation_policy: TrayActivationPolicy,
    /// 托盘外观主题模式。
    pub theme: TrayThemeMode,
    /// 心跳停滞判定超时时间（毫秒）。
    pub heartbeat_timeout_ms: u64,
    /// 上下文菜单呈现策略。
    pub menu_presentation_policy: TrayMenuPresentationPolicy,
    /// 自定义菜单认领超时回退时间（毫秒）。
    pub custom_menu_timeout_ms: u64,
}

impl Default for TrayConfig {
    fn default() -> Self {
        Self {
            tooltip: String::new(),
            icon: TrayIconSource::AppDefault,
            status: TrayStatus::Active,
            visible: true,
            menu: TrayMenuModel::default(),
            rescue_menu: TrayMenuModel::default(),
            activation_policy: TrayActivationPolicy::LeftActivateRightMenu,
            theme: TrayThemeMode::System,
            heartbeat_timeout_ms: DEFAULT_HEARTBEAT_TIMEOUT_MS,
            menu_presentation_policy: TrayMenuPresentationPolicy::CustomWithNativeFallback,
            custom_menu_timeout_ms: DEFAULT_CUSTOM_MENU_TIMEOUT_MS,
        }
    }
}

impl TrayConfig {
    /// 按给定悬停提示文案创建默认托盘配置。
    #[must_use]
    pub fn new(tooltip: impl Into<String>) -> Self {
        Self {
            tooltip: tooltip.into(),
            ..Self::default()
        }
    }

    /// 设置图标来源。
    #[must_use]
    pub fn with_icon(mut self, icon: TrayIconSource) -> Self {
        self.icon = icon;
        self
    }

    /// 设置托盘状态。
    #[must_use]
    pub const fn with_status(mut self, status: TrayStatus) -> Self {
        self.status = status;
        self
    }

    /// 设置初始可见性。
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// 设置常规声明式菜单树。
    #[must_use]
    pub fn with_menu(mut self, menu: TrayMenuModel) -> Self {
        self.menu = menu;
        self
    }

    /// 设置心跳停滞急救菜单树。
    #[must_use]
    pub fn with_rescue_menu(mut self, rescue_menu: TrayMenuModel) -> Self {
        self.rescue_menu = rescue_menu;
        self
    }

    /// 设置左键点击触发策略。
    #[must_use]
    pub const fn with_activation_policy(mut self, policy: TrayActivationPolicy) -> Self {
        self.activation_policy = policy;
        self
    }

    /// 设置托盘主题模式。
    #[must_use]
    pub const fn with_theme(mut self, theme: TrayThemeMode) -> Self {
        self.theme = theme;
        self
    }

    /// 设置心跳停滞判定阈值（毫秒）。
    #[must_use]
    pub const fn with_heartbeat_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.heartbeat_timeout_ms = timeout_ms;
        self
    }

    /// 设置上下文菜单呈现策略。
    #[must_use]
    pub const fn with_menu_presentation_policy(
        mut self,
        policy: TrayMenuPresentationPolicy,
    ) -> Self {
        self.menu_presentation_policy = policy;
        self
    }

    /// 设置自定义菜单认领超时时间（毫秒）。
    #[must_use]
    pub const fn with_custom_menu_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.custom_menu_timeout_ms = timeout_ms;
        self
    }
}

/// 每实例独立的主线程心跳停滞判定状态机（零全局静态状态）。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TrayHeartbeatState {
    timeout_ms: u64,
    last_heartbeat_ms: Option<u64>,
    forced_stalled: Option<bool>,
}

impl Default for TrayHeartbeatState {
    fn default() -> Self {
        Self::new(DEFAULT_HEARTBEAT_TIMEOUT_MS)
    }
}

impl TrayHeartbeatState {
    /// 使用指定超时阈值（毫秒）创建心跳状态机。
    #[must_use]
    pub const fn new(timeout_ms: u64) -> Self {
        Self {
            timeout_ms,
            last_heartbeat_ms: None,
            forced_stalled: None,
        }
    }

    /// 返回当前心跳停滞阈值（毫秒）。
    #[must_use]
    pub const fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// 更新心跳停滞阈值（毫秒）。
    pub fn set_timeout_ms(&mut self, timeout_ms: u64) {
        self.timeout_ms = timeout_ms;
    }

    /// 记录一次主线程心跳时间戳（毫秒）。
    pub fn record_heartbeat(&mut self, now_ms: u64) {
        self.last_heartbeat_ms = Some(now_ms);
    }

    /// 返回最近一次记录的心跳时间戳（毫秒）。
    #[must_use]
    pub const fn last_heartbeat_ms(&self) -> Option<u64> {
        self.last_heartbeat_ms
    }

    /// 设置或清除每实例独立的停滞状态覆写（传 `None` 恢复时钟判定）。
    pub fn set_forced_stalled(&mut self, forced: Option<bool>) {
        self.forced_stalled = forced;
    }

    /// 返回当前停滞覆写状态。
    #[must_use]
    pub const fn forced_stalled(&self) -> Option<bool> {
        self.forced_stalled
    }

    /// 判定在给定单调时钟时间戳（毫秒）下主线程心跳是否已停滞。
    ///
    /// 若未记录过任何心跳且未设置强制覆写，返回 `false`。
    #[must_use]
    pub fn is_stalled(&self, now_ms: u64) -> bool {
        if let Some(forced) = self.forced_stalled {
            return forced;
        }
        self.last_heartbeat_ms
            .is_some_and(|last| now_ms.saturating_sub(last) >= self.timeout_ms)
    }
}

/// 结合每实例心跳覆盖与进程主循环无锁阶段快照，计算托盘后端当前有效停滞状态。
///
/// 判定优先级：
/// 1. 显式 `forced_stalled` 覆写优先（用于确定性测试与手动强制切换）；
/// 2. 当平台主事件循环已活跃上报阶段（`main_loop_snap.seq > 0`）时，以主循环阶段为准：
///    - [`MainLoopPhase::IdleSleep`] 与 [`MainLoopPhase::ModalLoop`] 永不误判为卡死，
///      确保空闲休眠或最小化到托盘超过 3 秒后右键仍优先请求自绘菜单；
///    - [`MainLoopPhase::EventDispatch`]、[`MainLoopPhase::Rendering`] 与
///      [`MainLoopPhase::GpuRecovery`] 持续超过 `heartbeat.timeout_ms()` 即判定为
///      主线程卡死并直弹系统急救菜单；
/// 3. 尚未运行平台事件循环（`main_loop_snap.seq == 0`，如独立后端单测）时回退至
///    [`TrayHeartbeatState::is_stalled`]。
#[must_use]
pub fn resolve_effective_stalled(
    heartbeat: &TrayHeartbeatState,
    now_ms: u64,
    main_loop_snap: MainLoopHeartbeatSnapshot,
    main_loop_now_ms: u64,
) -> bool {
    if let Some(forced) = heartbeat.forced_stalled() {
        return forced;
    }
    if main_loop_snap.seq > 0 {
        return match main_loop_snap.phase {
            MainLoopPhase::IdleSleep | MainLoopPhase::ModalLoop => false,
            MainLoopPhase::EventDispatch
            | MainLoopPhase::Rendering
            | MainLoopPhase::GpuRecovery => {
                main_loop_now_ms.saturating_sub(main_loop_snap.entered_at_ms)
                    >= heartbeat.timeout_ms()
            }
        };
    }
    heartbeat.is_stalled(now_ms)
}
