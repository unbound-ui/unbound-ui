//! 独立多窗口旗舰演示体系（Multi-Window / Workbench / Docking / Window Chrome）。
//! lang-allow: bilingual standalone demo UI copy; Chinese is the zh-CN half
//!
//! 本模块将原本难以在主展厅单页卡片中充分展开的多窗口协作、工作台标签与空间管理、
//! 停靠分屏/标签撕出合回以及无边框窗口后景材质体验，收拢为可一键独立弹出的
//! [`StandaloneDemoApp`] 窗口体系，通过 [`DemoSessionHub`] 在同一进程内的多个窗口间
//! 实时同步状态与传递载荷。

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

use rustc_hash::FxHashMap;
use unbound_a11y::{A11yAction, Semantics};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, Locale, ViewBuilder,
    WindowBackdropMaterial, WindowCommand,
};
use unbound_gpu::atlas::{AtlasKind, AtlasUpload};
use unbound_icons::FluentIcon;
use unbound_input::{HitRegion, PointerButton};
use unbound_math::Rect;
use unbound_platform::WindowConfig;
use unbound_theme::ThemeKind;
use unbound_widgets::{
    SPLIT_HANDLE, SplitGripStyle, SplitterBarDesc, SplitterBarState, SplitterBarTokens,
    SplitterLineAlign, emit_splitter_bar,
};
use unbound_workspace::{
    AllowAllCloseHook, ClosedTabHistory, ContentId, SlotId, SwitchSpaceInPlaceOutcome,
    TabGroupColor, TabSlotKind, WindowId as WorkspaceWindowId, Workspace, WorkspacePolicy,
    WorkspaceSpaceIcon, WorkspaceSpaceId, WorkspaceSpaceManager,
};

use crate::canvas::{AlignX, AlignY, Canvas};
use crate::gallery::{Gallery, Labels, palette};
use crate::target::ROOT;
use crate::widgets::{self, ButtonVariant};

/// 独立演示窗口的标题栏逻辑高度。
const TITLE_BAR_H: f32 = 40.0;
/// 左侧交互引导栏逻辑宽度。
const GUIDE_SIDEBAR_W: f32 = 286.0;
/// 舞台外边距。
const STAGE_PAD: f32 = 16.0;
/// 单个演示窗事件回显日志保留上限。
const MAX_EVENT_LOG: usize = 8;
/// 跨窗协作广播消息保留上限。
const MAX_COLLAB_MESSAGES: usize = 16;
/// Docking 舞台分屏比例下限。
const DOCK_SPLIT_MIN_RATIO: f32 = 0.25;
/// Docking 舞台分屏比例上限。
const DOCK_SPLIT_MAX_RATIO: f32 = 0.75;
/// Docking 舞台默认等分比例。
const DOCK_SPLIT_DEFAULT_RATIO: f32 = 0.5;
/// Docking 分隔条键盘与无障碍步进比例（与 `5%` 步长对齐）。
const DOCK_SPLIT_STEP_RATIO: f32 = 0.05;
/// Docking 分隔条等分磁吸像素阈值（与 `SplitPaneDesc::snap_threshold_px` 一致）。
const DOCK_SPLIT_SNAP_THRESHOLD_PX: f32 = SPLIT_HANDLE * 2.0;

/// 旗舰独立演示窗口类型。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StandaloneDemoKind {
    /// 多窗口共享设备与实时跨窗协作同步演示。
    MultiWindow,
    /// 真实 `unbound_workspace::Workspace` 与 `WorkspaceSpaceManager` 多空间工作台演示。
    Workbench,
    /// 可拖拽分屏、停靠热区预览与跨窗标签撕出/合回演示。
    Docking,
    /// 无边框自绘标题栏、拖拽/双击最大化与 Mica / Acrylic / Solid 后景材质演示。
    WindowChrome,
}

impl StandaloneDemoKind {
    /// 全部旗舰独立演示类型（按首页展示顺序排列）。
    pub const ALL: [Self; 4] = [
        Self::MultiWindow,
        Self::Workbench,
        Self::Docking,
        Self::WindowChrome,
    ];

    /// 从 CLI 短名（slug）解析演示类型，支持大小写不敏感与下划线/连字符兼容。
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        let normalized = slug.trim().to_ascii_lowercase().replace('_', "-");
        match normalized.as_str() {
            "multi-window" | "multiwindow" => Some(Self::MultiWindow),
            "workbench" => Some(Self::Workbench),
            "docking" => Some(Self::Docking),
            "window-chrome" | "windowchrome" | "chrome" => Some(Self::WindowChrome),
            _ => None,
        }
    }

    /// 返回对应的 CLI 短名（slug）。
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::MultiWindow => "multi-window",
            Self::Workbench => "workbench",
            Self::Docking => "docking",
            Self::WindowChrome => "window-chrome",
        }
    }

    /// 返回在 [`Self::ALL`] 中的顺序索引。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::MultiWindow => 0,
            Self::Workbench => 1,
            Self::Docking => 2,
            Self::WindowChrome => 3,
        }
    }

    /// 按顺序索引反查演示类型。
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::MultiWindow),
            1 => Some(Self::Workbench),
            2 => Some(Self::Docking),
            3 => Some(Self::WindowChrome),
            _ => None,
        }
    }

    /// 返回对应语言的标题。
    #[must_use]
    pub const fn title(self, locale: Locale) -> &'static str {
        if locale.is_zh() {
            match self {
                Self::MultiWindow => "多窗口协作实验室",
                Self::Workbench => "工作台与命名空间",
                Self::Docking => "停靠分屏与标签撕出",
                Self::WindowChrome => "无边框窗口与后景材质",
            }
        } else {
            match self {
                Self::MultiWindow => "Multi-Window Sync Lab",
                Self::Workbench => "Workbench & Spaces",
                Self::Docking => "Docking & Tab Tear-Out",
                Self::WindowChrome => "Window Chrome & Backdrop",
            }
        }
    }

    /// 返回对应语言的简要说明。
    #[must_use]
    pub const fn summary(self, locale: Locale) -> &'static str {
        if locale.is_zh() {
            match self {
                Self::MultiWindow => {
                    "同一 VkDevice 与 MultiWindowCoordinator 下多扇独立交互窗口实时共享状态、计数器与广播消息。"
                }
                Self::Workbench => {
                    "内置真实 unbound-workspace 引擎：管理多命名空间、色彩组标签、竖排标签栏、拓扑撤销与新窗打开。"
                }
                Self::Docking => {
                    "拖拽中轴分隔条实时调分屏比例、预览五向停靠热区，并一键将标签撕出到新窗口再合回。"
                }
                Self::WindowChrome => {
                    "体验无边框自绘标题栏拖拽、双击最大化、三键控制与 Mica / Acrylic / Solid 后景实时切换。"
                }
            }
        } else {
            match self {
                Self::MultiWindow => {
                    "Multiple interactive windows on one shared VkDevice & MultiWindowCoordinator syncing live state."
                }
                Self::Workbench => {
                    "Live unbound-workspace kernel: named spaces, color-grouped tabs, vertical strip, undo/redo, and new-window pop-out."
                }
                Self::Docking => {
                    "Drag the center splitter, preview 5 dock zones, tear out a tab into its own window, and dock it back."
                }
                Self::WindowChrome => {
                    "Frameless custom title bar drag, double-click maximize, caption buttons, and live Mica/Acrylic/Solid backdrop."
                }
            }
        }
    }

    /// 返回对应语言的四步交互体验清单（每步由真实用户操作自动勾选）。
    #[must_use]
    pub const fn guide_steps(self, locale: Locale) -> &'static [&'static str] {
        if locale.is_zh() {
            match self {
                Self::MultiWindow => &[
                    "点击 +1 / -1 更新共享计数器",
                    "发送一条跨窗广播消息",
                    "再开一扇协作窗观察实时同步",
                    "切换深色/浅色主题",
                ],
                Self::Workbench => &[
                    "切换命名空间（Design / Code / Debug）",
                    "点击 + 新建标签或 × 关闭标签",
                    "切换水平 / 垂直标签栏布局",
                    "执行拓扑 Undo/Redo 或在新窗打开空间",
                ],
                Self::Docking => &[
                    "拖拽中间分隔条调整分屏比例",
                    "切换停靠热区预览（左/右/上/下/合并）",
                    "点击「撕出为独立窗口」弹出新窗",
                    "在新窗中点击「合回原工作区」",
                ],
                Self::WindowChrome => &[
                    "切换 Mica / Acrylic / Solid 后景材质",
                    "切换最大化或还原窗口状态",
                    "在标题栏空白处拖拽移动窗口",
                    "切换深浅色主题观察材质层次",
                ],
            }
        } else {
            match self {
                Self::MultiWindow => &[
                    "Click +1 / -1 on the shared counter",
                    "Broadcast a cross-window message",
                    "Spawn another peer window to see live sync",
                    "Toggle Light / Dark theme",
                ],
                Self::Workbench => &[
                    "Switch named spaces (Design / Code / Debug)",
                    "Add (+) or close (x) a workspace tab",
                    "Toggle Horizontal / Vertical tab strip",
                    "Trigger Topology Undo/Redo or Open in New Window",
                ],
                Self::Docking => &[
                    "Drag the center divider to resize panes",
                    "Preview dock zones (Left/Right/Top/Bottom/Merge)",
                    "Tear out the active tab into a new window",
                    "Dock the torn-out tab back into the workspace",
                ],
                Self::WindowChrome => &[
                    "Switch Mica / Acrylic / Solid backdrop material",
                    "Toggle window Maximize / Restore state",
                    "Drag the frameless title bar region",
                    "Toggle Light / Dark theme to inspect chrome",
                ],
            }
        }
    }

    /// 返回首页与引导栏使用的图标。
    #[must_use]
    pub const fn icon(self) -> FluentIcon {
        match self {
            Self::MultiWindow => FluentIcon::Sync,
            Self::Workbench => FluentIcon::Layers,
            Self::Docking => FluentIcon::Grid,
            Self::WindowChrome => FluentIcon::Snap,
        }
    }

    /// 构造启动该独立演示窗口的默认 [`WindowConfig`]。
    #[must_use]
    pub fn default_window_config(self, locale: Locale) -> WindowConfig {
        let (width, height) = match self {
            Self::MultiWindow => (980, 660),
            Self::Workbench => (1120, 720),
            Self::Docking => (1100, 700),
            Self::WindowChrome => (960, 640),
        };
        let backdrop = match self {
            Self::WindowChrome => Some(WindowBackdropMaterial::Mica),
            _ => None,
        };
        WindowConfig {
            title: format!("Unbound UI — {}", self.title(locale)),
            width,
            height,
            resizable: true,
            decorations: false,
            min_width: 720,
            min_height: 480,
            visible: true,
            backdrop,
            ..Default::default()
        }
    }
}

/// 跨窗口撕出/合回时携带的标签载荷。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferredTab {
    /// 标签唯一标识。
    pub id: u64,
    /// 标签显示标题。
    pub title: String,
    /// 标签内容摘要。
    pub subtitle: String,
    /// 标签强调色索引（`0..4`）。
    pub accent_index: usize,
}

/// 通过 [`DemoSessionHub`] 传递给 [`MultiWindowFactory`] 的新窗口启动请求。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandaloneDemoRequest {
    /// 要启动的独立演示类型。
    pub kind: StandaloneDemoKind,
    /// 继承的界面语言。
    pub locale: Locale,
    /// 继承的深浅色主题。
    pub dark: bool,
    /// 可选：从 Docking 窗口撕出的独立标签载荷。
    pub initial_tab: Option<TransferredTab>,
    /// 可选：从 Workbench 窗口在新窗打开的命名空间名称。
    pub initial_space_name: Option<String>,
}

impl StandaloneDemoRequest {
    /// 构造标准独立演示窗口启动请求。
    #[must_use]
    pub fn new(kind: StandaloneDemoKind, locale: Locale, dark: bool) -> Self {
        Self {
            kind,
            locale,
            dark,
            initial_tab: None,
            initial_space_name: None,
        }
    }

    /// 附带撕出的标签载荷（用于 Docking 独立窗口弹出）。
    #[must_use]
    pub fn with_initial_tab(mut self, tab: TransferredTab) -> Self {
        self.initial_tab = Some(tab);
        self
    }

    /// 附带命名空间名称（用于 Workbench 在新窗口打开空间）。
    #[must_use]
    pub fn with_initial_space_name(mut self, name: impl Into<String>) -> Self {
        self.initial_space_name = Some(name.into());
        self
    }
}

#[derive(Debug, Default)]
struct DemoSessionState {
    launch_queue: VecDeque<StandaloneDemoRequest>,
    collab_counter: i64,
    collab_messages: Vec<String>,
    open_window_count: usize,
    next_window_seq: u64,
    revision: u64,
    transferred_tabs: Vec<TransferredTab>,
    returned_tabs: Vec<TransferredTab>,
}

/// 进程内多窗口共享协调中心。
///
/// 负责：
/// 1. 传递待打开窗口的 [`StandaloneDemoRequest`] 队列给 `MultiWindowFactory`；
/// 2. 维护多窗口协作计数器、广播消息与全局打开窗口数；
/// 3. 维护 Docking 撕出标签记录与合回原工作区的待回收队列。
#[derive(Debug, Default)]
pub struct DemoSessionHub {
    inner: Mutex<DemoSessionState>,
}

impl DemoSessionHub {
    /// 创建进程内共享协调中心实例。
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, DemoSessionState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// 入队一个新的独立演示窗口启动请求。
    pub fn enqueue_launch(&self, request: StandaloneDemoRequest) {
        let mut state = self.lock_state();
        state.launch_queue.push_back(request);
        state.revision = state.revision.wrapping_add(1);
    }

    /// 出队下一个待启动的独立演示窗口请求（供 `MultiWindowFactory` 消费）。
    #[must_use]
    pub fn pop_launch(&self) -> Option<StandaloneDemoRequest> {
        let mut state = self.lock_state();
        state.launch_queue.pop_front()
    }

    /// 注册一扇新打开的窗口，返回单调递增窗口序号并增加打开计数。
    pub fn register_window(&self) -> u64 {
        let mut state = self.lock_state();
        state.next_window_seq = state.next_window_seq.saturating_add(1);
        state.open_window_count = state.open_window_count.saturating_add(1);
        state.revision = state.revision.wrapping_add(1);
        state.next_window_seq
    }

    /// 注销已关闭的窗口，递减打开计数。
    pub fn unregister_window(&self) {
        let mut state = self.lock_state();
        state.open_window_count = state.open_window_count.saturating_sub(1);
        state.revision = state.revision.wrapping_add(1);
    }

    /// 当前进程内已打开的演示窗口数量。
    #[must_use]
    pub fn open_window_count(&self) -> usize {
        self.lock_state().open_window_count
    }

    /// 当前全局状态修订号（任意跨窗变更均递增，供其他窗口在 `Tick` 时即时重绘）。
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.lock_state().revision
    }

    /// 读取当前跨窗共享计数器值。
    #[must_use]
    pub fn collab_counter(&self) -> i64 {
        self.lock_state().collab_counter
    }

    /// 增减跨窗共享计数器并追加一条同步广播日志，返回新值。
    pub fn adjust_collab_counter(&self, delta: i64, source_label: &str) -> i64 {
        let mut state = self.lock_state();
        state.collab_counter = state.collab_counter.saturating_add(delta);
        let value = state.collab_counter;
        let sign = if delta >= 0 { "+" } else { "" };
        push_bounded_message(
            &mut state.collab_messages,
            format!("{source_label}: counter {sign}{delta} -> {value}"),
        );
        state.revision = state.revision.wrapping_add(1);
        value
    }

    /// 向所有协作窗口广播一条文本消息。
    pub fn broadcast_message(&self, message: impl Into<String>) {
        let mut state = self.lock_state();
        push_bounded_message(&mut state.collab_messages, message.into());
        state.revision = state.revision.wrapping_add(1);
    }

    /// 读取近期跨窗广播消息快照。
    #[must_use]
    pub fn collab_messages(&self) -> Vec<String> {
        self.lock_state().collab_messages.clone()
    }

    /// 记录一张已从 Docking 主窗口撕出的标签。
    pub fn record_torn_out_tab(&self, tab: TransferredTab) {
        let mut state = self.lock_state();
        state.transferred_tabs.push(tab);
        state.revision = state.revision.wrapping_add(1);
    }

    /// 查看当前处于独立窗口中的已撕出标签列表。
    #[must_use]
    pub fn transferred_tabs(&self) -> Vec<TransferredTab> {
        self.lock_state().transferred_tabs.clone()
    }

    /// 将撕出的标签送回主 Docking 工作区待回收队列。
    pub fn return_tab_to_docking(&self, tab: TransferredTab) {
        let mut state = self.lock_state();
        state.transferred_tabs.retain(|item| item.id != tab.id);
        state.returned_tabs.push(tab);
        state.revision = state.revision.wrapping_add(1);
    }

    /// 由主 Docking 窗口排空所有已合回的标签。
    #[must_use]
    pub fn take_returned_tabs(&self) -> Vec<TransferredTab> {
        let mut state = self.lock_state();
        if state.returned_tabs.is_empty() {
            return Vec::new();
        }
        state.revision = state.revision.wrapping_add(1);
        core::mem::take(&mut state.returned_tabs)
    }

    /// 重置协作计数器与广播消息（保留窗口计数）。
    pub fn reset_collab_state(&self) {
        let mut state = self.lock_state();
        state.collab_counter = 0;
        state.collab_messages.clear();
        state.revision = state.revision.wrapping_add(1);
    }
}

fn push_bounded_message(messages: &mut Vec<String>, message: String) {
    messages.push(message);
    if messages.len() > MAX_COLLAB_MESSAGES {
        let excess = messages.len() - MAX_COLLAB_MESSAGES;
        messages.drain(0..excess);
    }
}

/// Docking 舞台五向停靠热区预览模式。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DockPreviewZone {
    Left,
    Right,
    Top,
    Bottom,
    CenterMerge,
}

impl DockPreviewZone {
    const ALL: [Self; 5] = [
        Self::Left,
        Self::Right,
        Self::Top,
        Self::Bottom,
        Self::CenterMerge,
    ];

    const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Left),
            1 => Some(Self::Right),
            2 => Some(Self::Top),
            3 => Some(Self::Bottom),
            4 => Some(Self::CenterMerge),
            _ => None,
        }
    }

    const fn label(self, locale: Locale) -> &'static str {
        if locale.is_zh() {
            match self {
                Self::Left => "左停靠",
                Self::Right => "右停靠",
                Self::Top => "上停靠",
                Self::Bottom => "下停靠",
                Self::CenterMerge => "居中合并",
            }
        } else {
            match self {
                Self::Left => "Left",
                Self::Right => "Right",
                Self::Top => "Top",
                Self::Bottom => "Bottom",
                Self::CenterMerge => "Center Merge",
            }
        }
    }
}

// ── 独立演示窗口稳定控件键命名空间 ──

const fn demo_node(tag: u32, idx: u32) -> u64 {
    0x5344_0000_0000_0000u64 | ((tag as u64) << 32) | (idx as u64)
}

const NODE_MINIMIZE: u64 = demo_node(1, 1);
const NODE_MAXIMIZE: u64 = demo_node(1, 2);
const NODE_CLOSE: u64 = demo_node(1, 3);
const NODE_TOGGLE_THEME: u64 = demo_node(1, 4);
const NODE_TOGGLE_LOCALE: u64 = demo_node(1, 5);
const NODE_RESET_DEMO: u64 = demo_node(2, 1);
const NODE_OPEN_PEER: u64 = demo_node(2, 2);

const NODE_MW_INC: u64 = demo_node(10, 1);
const NODE_MW_DEC: u64 = demo_node(10, 2);
const NODE_MW_BROADCAST: u64 = demo_node(10, 3);
const NODE_MW_SPAWN: u64 = demo_node(10, 4);

const NODE_WB_ADD_TAB: u64 = demo_node(20, 1);
const NODE_WB_TOGGLE_VERT: u64 = demo_node(20, 2);
const NODE_WB_OPEN_NEW_WIN: u64 = demo_node(20, 3);
const NODE_WB_UNDO: u64 = demo_node(20, 4);
const NODE_WB_REDO: u64 = demo_node(20, 5);
const TAG_WB_SPACE: u32 = 21;
const TAG_WB_TAB: u32 = 22;
const TAG_WB_TAB_CLOSE: u32 = 23;

/// Docking 舞台中轴分隔条稳定控件节点 ID。
pub const NODE_DOCK_SPLITTER: u64 = demo_node(30, 1);
const NODE_DOCK_TEAR_OUT: u64 = demo_node(30, 2);
const NODE_DOCK_RETURN: u64 = demo_node(30, 3);
const TAG_DOCK_ZONE: u32 = 31;
const TAG_DOCK_LEFT_TAB: u32 = 32;
const TAG_DOCK_RIGHT_TAB: u32 = 33;

const NODE_CHROME_MICA: u64 = demo_node(40, 1);
const NODE_CHROME_ACRYLIC: u64 = demo_node(40, 2);
const NODE_CHROME_SOLID: u64 = demo_node(40, 3);
const NODE_CHROME_TOGGLE_MAX: u64 = demo_node(40, 4);

const fn decode_demo_node(node: u64) -> Option<(u32, u32)> {
    if (node >> 48) != 0x5344 {
        return None;
    }
    let tag = ((node >> 32) & 0xffff) as u32;
    let idx = (node & 0xffff_ffff) as u32;
    Some((tag, idx))
}

/// 独立旗舰演示窗口应用（实现 [`unbound_app::Application`]）。
pub struct StandaloneDemoApp {
    kind: StandaloneDemoKind,
    hub: Arc<DemoSessionHub>,
    window_seq: u64,
    locale: Locale,
    dark: bool,
    window_maximized: bool,
    backdrop: WindowBackdropMaterial,
    scene: Gallery,
    labels: Option<Labels>,
    regions: Vec<HitRegion>,
    focus_order: Vec<u64>,
    semantics: Semantics,
    node_spans: FxHashMap<u64, (u32, u32)>,
    checklist: [bool; 4],
    event_log: VecDeque<String>,
    last_hub_revision: u64,
    last_viewport: (f32, f32),
    effective_scale: f32,
    dragging_splitter: bool,
    splitter_snapped: bool,
    splitter_drag_origin: Option<f32>,
    splitter_track: Rect,
    detached_tab: Option<TransferredTab>,
    is_detached_window: bool,
    initial_space_label: Option<String>,
    // ── Workbench 真实内核状态 ──
    workspace: Workspace,
    space_manager: WorkspaceSpaceManager,
    active_space_id: WorkspaceSpaceId,
    space_ids: Vec<WorkspaceSpaceId>,
    tab_titles: FxHashMap<u64, String>,
    next_content_id: u64,
    // ── Docking 舞台状态 ──
    dock_split_ratio: f32,
    dock_preview_zone: DockPreviewZone,
    dock_left_tabs: Vec<TransferredTab>,
    dock_right_tabs: Vec<TransferredTab>,
    dock_active_left: usize,
    dock_active_right: usize,
    // ── WindowChrome 遥测 ──
    chrome_drag_count: u32,
}

impl Drop for StandaloneDemoApp {
    fn drop(&mut self) {
        self.hub.unregister_window();
    }
}

impl StandaloneDemoApp {
    /// 根据启动请求与共享协调中心构造独立演示窗口应用实例。
    #[must_use]
    pub fn from_request(request: StandaloneDemoRequest, hub: Arc<DemoSessionHub>) -> Self {
        let window_seq = hub.register_window();
        let last_hub_revision = hub.revision();
        let backdrop = match request.kind {
            StandaloneDemoKind::WindowChrome => WindowBackdropMaterial::Mica,
            _ => WindowBackdropMaterial::None,
        };
        let (workspace, space_manager, active_space_id, space_ids, tab_titles, next_content_id) =
            build_initial_workbench(window_seq);
        let (dock_left_tabs, dock_right_tabs) = build_initial_docking_tabs();

        let mut app = Self {
            kind: request.kind,
            hub,
            window_seq,
            locale: request.locale,
            dark: request.dark,
            window_maximized: false,
            backdrop,
            scene: Gallery::new(),
            labels: Some(Labels::new()),
            regions: Vec::new(),
            focus_order: Vec::new(),
            semantics: Semantics::new(ROOT),
            node_spans: FxHashMap::default(),
            checklist: [false; 4],
            event_log: VecDeque::new(),
            last_hub_revision,
            last_viewport: (1024.0, 680.0),
            effective_scale: 1.0,
            dragging_splitter: false,
            splitter_snapped: false,
            splitter_drag_origin: None,
            splitter_track: Rect::new(320.0, 120.0, 640.0, 420.0),
            is_detached_window: request.initial_tab.is_some(),
            detached_tab: request.initial_tab,
            initial_space_label: request.initial_space_name,
            workspace,
            space_manager,
            active_space_id,
            space_ids,
            tab_titles,
            next_content_id,
            dock_split_ratio: 0.5,
            dock_preview_zone: DockPreviewZone::Right,
            dock_left_tabs,
            dock_right_tabs,
            dock_active_left: 0,
            dock_active_right: 0,
            chrome_drag_count: 0,
        };
        app.push_log(format!(
            "Window #{} ready ({})",
            app.window_seq,
            app.kind.slug()
        ));
        app
    }

    /// 便捷构造函数：按演示类型与共享协调中心创建独立窗口。
    #[must_use]
    pub fn new(
        kind: StandaloneDemoKind,
        hub: Arc<DemoSessionHub>,
        locale: Locale,
        dark: bool,
    ) -> Self {
        Self::from_request(StandaloneDemoRequest::new(kind, locale, dark), hub)
    }

    /// 返回当前演示类型。
    #[must_use]
    pub const fn kind(&self) -> StandaloneDemoKind {
        self.kind
    }

    /// 返回进程内共享协调中心引用。
    #[must_use]
    pub const fn hub(&self) -> &Arc<DemoSessionHub> {
        &self.hub
    }

    /// 返回本窗口分配的序号。
    #[must_use]
    pub const fn window_seq(&self) -> u64 {
        self.window_seq
    }

    /// 返回四步体验清单当前的完成态快照。
    #[must_use]
    pub const fn checklist(&self) -> [bool; 4] {
        self.checklist
    }

    /// 返回已完成体验步数。
    #[must_use]
    pub fn completed_steps(&self) -> usize {
        self.checklist.iter().filter(|&&done| done).count()
    }

    /// 返回 Docking 当前分屏比例。
    #[must_use]
    pub const fn dock_split_ratio(&self) -> f32 {
        self.dock_split_ratio
    }

    /// 返回 Docking 中轴分隔条当前是否处于等分磁吸状态。
    #[must_use]
    pub const fn dock_splitter_snapped(&self) -> bool {
        self.dragging_splitter && self.splitter_snapped
    }

    /// 返回最新一帧构建的命中热区列表（供集成测试与检查使用）。
    #[must_use]
    pub fn regions(&self) -> &[HitRegion] {
        &self.regions
    }

    /// 返回最新一帧构建的无障碍语义树（供集成测试与检查使用）。
    #[must_use]
    pub const fn semantics(&self) -> &Semantics {
        &self.semantics
    }

    /// 返回最新一帧构建的场景图元集合（供集成测试与检查使用）。
    #[must_use]
    pub const fn scene(&self) -> &Gallery {
        &self.scene
    }

    /// 返回指定控件节点在最新一帧场景中的图元跨度 `[start, end)`。
    #[must_use]
    pub fn node_span(&self, node: u64) -> Option<(u32, u32)> {
        self.node_spans.get(&node).copied()
    }

    /// 返回 Docking 当前停靠预览热区。
    #[must_use]
    pub const fn dock_preview_zone(&self) -> DockPreviewZone {
        self.dock_preview_zone
    }

    /// 返回 WindowChrome 当前后景材质。
    #[must_use]
    pub const fn backdrop(&self) -> WindowBackdropMaterial {
        self.backdrop
    }

    /// 返回内置真实 [`Workspace`] 的只读引用（供单测与检查使用）。
    #[must_use]
    pub const fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// 返回当前是否处于撕出标签独立窗口模式。
    #[must_use]
    pub const fn detached_tab(&self) -> Option<&TransferredTab> {
        self.detached_tab.as_ref()
    }

    fn push_log(&mut self, entry: impl Into<String>) {
        self.event_log.push_front(entry.into());
        while self.event_log.len() > MAX_EVENT_LOG {
            self.event_log.pop_back();
        }
    }

    fn complete_step(&mut self, index: usize) {
        if let Some(slot) = self.checklist.get_mut(index) {
            *slot = true;
        }
    }

    fn reset_demo(&mut self, ctx: &mut AppContext) {
        self.checklist = [false; 4];
        self.event_log.clear();
        match self.kind {
            StandaloneDemoKind::MultiWindow => {
                self.hub.reset_collab_state();
            }
            StandaloneDemoKind::Workbench => {
                let (
                    workspace,
                    space_manager,
                    active_space_id,
                    space_ids,
                    tab_titles,
                    next_content_id,
                ) = build_initial_workbench(self.window_seq);
                self.workspace = workspace;
                self.space_manager = space_manager;
                self.active_space_id = active_space_id;
                self.space_ids = space_ids;
                self.tab_titles = tab_titles;
                self.next_content_id = next_content_id;
            }
            StandaloneDemoKind::Docking => {
                let (left, right) = build_initial_docking_tabs();
                self.dock_left_tabs = left;
                self.dock_right_tabs = right;
                self.dock_active_left = 0;
                self.dock_active_right = 0;
                self.dock_split_ratio = DOCK_SPLIT_DEFAULT_RATIO;
                self.dragging_splitter = false;
                self.splitter_snapped = false;
                self.splitter_drag_origin = None;
                self.dock_preview_zone = DockPreviewZone::Right;
            }
            StandaloneDemoKind::WindowChrome => {
                self.backdrop = WindowBackdropMaterial::Mica;
                self.chrome_drag_count = 0;
                ctx.set_backdrop(Some(self.backdrop));
            }
        }
        self.push_log("Demo state reset");
    }

    fn spawn_window(&mut self, request: StandaloneDemoRequest, ctx: &mut AppContext) {
        let cfg = request.kind.default_window_config(request.locale);
        self.hub.enqueue_launch(request);
        ctx.push_window_command(WindowCommand::OpenWindow(cfg));
    }

    fn handle_click(&mut self, node: u64, ctx: &mut AppContext) {
        match node {
            NODE_MINIMIZE => {
                ctx.push_window_command(WindowCommand::Minimize);
                self.push_log("Window: Minimize");
                return;
            }
            NODE_MAXIMIZE | NODE_CHROME_TOGGLE_MAX => {
                self.window_maximized = !self.window_maximized;
                ctx.push_window_command(WindowCommand::ToggleMaximize);
                if self.kind == StandaloneDemoKind::WindowChrome {
                    self.complete_step(1);
                }
                self.push_log(if self.window_maximized {
                    "Window: Maximize"
                } else {
                    "Window: Restore"
                });
                return;
            }
            NODE_CLOSE => {
                ctx.push_window_command(WindowCommand::Close);
                return;
            }
            NODE_TOGGLE_THEME => {
                self.dark = !self.dark;
                ctx.theme = crate::theme::from_dark(self.dark);
                if matches!(
                    self.kind,
                    StandaloneDemoKind::MultiWindow | StandaloneDemoKind::WindowChrome
                ) {
                    self.complete_step(3);
                }
                self.push_log(if self.dark {
                    "Theme -> Dark"
                } else {
                    "Theme -> Light"
                });
                return;
            }
            NODE_TOGGLE_LOCALE => {
                self.locale = if self.locale.is_zh() {
                    Locale::EnUs
                } else {
                    Locale::ZhCn
                };
                ctx.set_locale_enum(self.locale);
                self.push_log(format!("Locale -> {}", self.locale.tag()));
                return;
            }
            NODE_RESET_DEMO => {
                self.reset_demo(ctx);
                return;
            }
            NODE_OPEN_PEER | NODE_MW_SPAWN => {
                let req = StandaloneDemoRequest::new(self.kind, self.locale, self.dark);
                self.spawn_window(req, ctx);
                if self.kind == StandaloneDemoKind::MultiWindow {
                    self.complete_step(2);
                }
                self.push_log(format!("Spawned peer {} window", self.kind.slug()));
                return;
            }
            NODE_MW_INC => {
                let source = format!("Win#{}", self.window_seq);
                let next = self.hub.adjust_collab_counter(1, &source);
                self.complete_step(0);
                self.push_log(format!("Shared counter -> {next}"));
                return;
            }
            NODE_MW_DEC => {
                let source = format!("Win#{}", self.window_seq);
                let next = self.hub.adjust_collab_counter(-1, &source);
                self.complete_step(0);
                self.push_log(format!("Shared counter -> {next}"));
                return;
            }
            NODE_MW_BROADCAST => {
                let count = self.hub.collab_messages().len() + 1;
                let msg = format!("Win#{} broadcast ping #{count}", self.window_seq);
                self.hub.broadcast_message(msg.clone());
                self.complete_step(1);
                self.push_log(msg);
                return;
            }
            NODE_WB_ADD_TAB => {
                self.workbench_add_tab();
                return;
            }
            NODE_WB_TOGGLE_VERT => {
                let vert = self.workspace.toggle_vertical_tabs();
                self.complete_step(2);
                self.push_log(if vert {
                    "Workbench: Vertical tab strip"
                } else {
                    "Workbench: Horizontal tab strip"
                });
                return;
            }
            NODE_WB_OPEN_NEW_WIN => {
                let space_name = self
                    .space_manager
                    .space(self.active_space_id)
                    .map_or_else(|| "Workspace".to_string(), |s| s.name.clone());
                let req = StandaloneDemoRequest::new(
                    StandaloneDemoKind::Workbench,
                    self.locale,
                    self.dark,
                )
                .with_initial_space_name(space_name.clone());
                self.spawn_window(req, ctx);
                self.complete_step(3);
                self.push_log(format!("Opened space `{space_name}` in new window"));
                return;
            }
            NODE_WB_UNDO => {
                if self.workspace.undo_topology().is_ok() {
                    self.complete_step(3);
                    self.push_log("Workbench: Topology Undo");
                }
                return;
            }
            NODE_WB_REDO => {
                if self.workspace.redo_topology().is_ok() {
                    self.complete_step(3);
                    self.push_log("Workbench: Topology Redo");
                }
                return;
            }
            NODE_DOCK_TEAR_OUT => {
                self.docking_tear_out_active_tab(ctx);
                return;
            }
            NODE_DOCK_RETURN => {
                if let Some(tab) = self.detached_tab.take() {
                    let title = tab.title.clone();
                    self.hub.return_tab_to_docking(tab);
                    self.complete_step(3);
                    self.push_log(format!("Returned `{title}` to main Docking window"));
                    ctx.push_window_command(WindowCommand::Close);
                }
                return;
            }
            NODE_CHROME_MICA => {
                self.set_chrome_backdrop(WindowBackdropMaterial::Mica, "Mica", ctx);
                return;
            }
            NODE_CHROME_ACRYLIC => {
                self.set_chrome_backdrop(WindowBackdropMaterial::Acrylic, "Acrylic", ctx);
                return;
            }
            NODE_CHROME_SOLID => {
                self.set_chrome_backdrop(WindowBackdropMaterial::None, "Solid", ctx);
                return;
            }
            _ => {}
        }

        if let Some((tag, idx)) = decode_demo_node(node) {
            match tag {
                TAG_WB_SPACE => self.workbench_switch_space(idx as usize),
                TAG_WB_TAB => self.workbench_activate_slot(SlotId::new(u64::from(idx))),
                TAG_WB_TAB_CLOSE => self.workbench_close_slot(SlotId::new(u64::from(idx))),
                TAG_DOCK_ZONE => {
                    if let Some(zone) = DockPreviewZone::from_index(idx as usize) {
                        self.dock_preview_zone = zone;
                        self.complete_step(1);
                        self.push_log(format!("Dock preview -> {}", zone.label(Locale::EnUs)));
                    }
                }
                TAG_DOCK_LEFT_TAB => {
                    let i = idx as usize;
                    if i < self.dock_left_tabs.len() {
                        self.dock_active_left = i;
                        self.push_log(format!("Left pane -> {}", self.dock_left_tabs[i].title));
                    }
                }
                TAG_DOCK_RIGHT_TAB => {
                    let i = idx as usize;
                    if i < self.dock_right_tabs.len() {
                        self.dock_active_right = i;
                        self.push_log(format!("Right pane -> {}", self.dock_right_tabs[i].title));
                    }
                }
                _ => {}
            }
        }
    }

    fn set_chrome_backdrop(
        &mut self,
        material: WindowBackdropMaterial,
        label: &str,
        ctx: &mut AppContext,
    ) {
        self.backdrop = material;
        ctx.set_backdrop(if material == WindowBackdropMaterial::None {
            None
        } else {
            Some(material)
        });
        self.complete_step(0);
        self.push_log(format!("Backdrop -> {label}"));
    }

    fn workbench_add_tab(&mut self) {
        let group_id = self.workspace.focused_group_id();
        let cid = self.next_content_id;
        self.next_content_id = self.next_content_id.saturating_add(1);
        let title = format!("Tab #{cid}");
        if self
            .workspace
            .add_tab(group_id, ContentId::new(cid), false)
            .is_ok()
        {
            self.tab_titles.insert(cid, title.clone());
            self.complete_step(1);
            self.push_log(format!("Workbench: Added {title}"));
        }
    }

    fn workbench_activate_slot(&mut self, slot_id: SlotId) {
        let group_id = self.workspace.focused_group_id();
        if self.workspace.activate_tab(group_id, slot_id).is_ok() {
            self.push_log(format!("Workbench: Activated slot {}", slot_id.raw()));
        }
    }

    fn workbench_close_slot(&mut self, slot_id: SlotId) {
        let group_id = self.workspace.focused_group_id();
        let mut hook = AllowAllCloseHook;
        let fallback_cid = self.next_content_id;
        let outcome = self.workspace.close_tab(group_id, slot_id, &mut hook, || {
            ContentId::new(fallback_cid)
        });
        if outcome.is_ok() {
            self.complete_step(1);
            self.push_log(format!("Workbench: Closed slot {}", slot_id.raw()));
        }
    }

    fn workbench_switch_space(&mut self, index: usize) {
        let Some(&target_space_id) = self.space_ids.get(index) else {
            return;
        };
        if target_space_id == self.active_space_id {
            return;
        }
        let history = ClosedTabHistory::default();
        let snapshots = BTreeMap::new();
        if let Ok(SwitchSpaceInPlaceOutcome::Switched {
            space_id,
            workspace,
            ..
        }) = self.space_manager.switch_space_in_place(
            &self.workspace,
            &history,
            snapshots,
            target_space_id,
        ) {
            self.workspace = workspace;
            self.active_space_id = space_id;
            self.complete_step(0);
            let name = self
                .space_manager
                .space(space_id)
                .map_or("Space", |s| s.name.as_str());
            self.push_log(format!("Workbench: Switched space -> {name}"));
        }
    }

    fn docking_tear_out_active_tab(&mut self, ctx: &mut AppContext) {
        if self.dock_left_tabs.len() <= 1 {
            self.push_log("Keep at least 1 tab in main pane before tearing out");
            return;
        }
        let idx = self.dock_active_left.min(self.dock_left_tabs.len() - 1);
        let tab = self.dock_left_tabs.remove(idx);
        self.dock_active_left = self
            .dock_active_left
            .min(self.dock_left_tabs.len().saturating_sub(1));
        let title = tab.title.clone();
        self.hub.record_torn_out_tab(tab.clone());
        let req = StandaloneDemoRequest::new(StandaloneDemoKind::Docking, self.locale, self.dark)
            .with_initial_tab(tab);
        self.spawn_window(req, ctx);
        self.complete_step(2);
        self.push_log(format!("Tore out `{title}` into standalone window"));
    }

    fn poll_hub_sync(&mut self) -> bool {
        let mut changed = false;
        let rev = self.hub.revision();
        if rev != self.last_hub_revision {
            self.last_hub_revision = rev;
            changed = true;
        }
        if self.kind == StandaloneDemoKind::Docking && !self.is_detached_window {
            let returned = self.hub.take_returned_tabs();
            if !returned.is_empty() {
                for tab in returned {
                    let title = tab.title.clone();
                    self.dock_left_tabs.push(tab);
                    self.dock_active_left = self.dock_left_tabs.len().saturating_sub(1);
                    self.push_log(format!("Docked `{title}` back into left pane"));
                }
                self.complete_step(3);
                changed = true;
            }
        }
        changed
    }

    fn update_splitter_from_x(&mut self, pointer_x: f32) {
        let length = (self.splitter_track.size.x - SPLIT_HANDLE).max(1.0);
        let center_offset = pointer_x - self.splitter_track.origin.x - SPLIT_HANDLE * 0.5;
        let clamped = (center_offset / length).clamp(DOCK_SPLIT_MIN_RATIO, DOCK_SPLIT_MAX_RATIO);
        let dist_px = (clamped - DOCK_SPLIT_DEFAULT_RATIO).abs() * length;
        let (ratio, snapped) = if dist_px <= DOCK_SPLIT_SNAP_THRESHOLD_PX {
            (DOCK_SPLIT_DEFAULT_RATIO, true)
        } else {
            (clamped, false)
        };
        self.splitter_snapped = snapped;
        if (ratio - self.dock_split_ratio).abs() > 0.002 || snapped {
            self.dock_split_ratio = ratio;
            self.complete_step(0);
        }
    }

    fn reset_dock_splitter(&mut self) {
        self.dock_split_ratio = DOCK_SPLIT_DEFAULT_RATIO;
        self.dragging_splitter = false;
        self.splitter_snapped = false;
        self.splitter_drag_origin = None;
        self.complete_step(0);
        self.push_log("Splitter reset -> 50% / 50%");
    }

    fn nudge_dock_splitter(&mut self, delta_ratio: f32) -> bool {
        let next =
            (self.dock_split_ratio + delta_ratio).clamp(DOCK_SPLIT_MIN_RATIO, DOCK_SPLIT_MAX_RATIO);
        if (next - self.dock_split_ratio).abs() <= f32::EPSILON {
            return false;
        }
        self.dock_split_ratio = next;
        self.splitter_snapped = false;
        self.complete_step(0);
        self.push_log(format!(
            "Splitter -> {:.0}% / {:.0}%",
            self.dock_split_ratio * 100.0,
            (1.0 - self.dock_split_ratio) * 100.0
        ));
        true
    }

    fn rebuild_scene(&mut self, viewport: (f32, f32), view: &mut ViewBuilder<'_>) {
        self.last_viewport = viewport;
        let focused = view.ctx.focused;
        let hovered = view.ctx.hovered;
        let pressed = view.ctx.pressed;
        let high_contrast = view.ctx.theme == unbound_theme::ThemeKind::HighContrast;
        let backdrop_active = view.ctx.backdrop_active;
        let mut labels = self.labels.take().unwrap_or_default();
        labels.set_raster_scale(self.effective_scale);
        let pal = palette();
        let mut scene = Gallery::new();
        let mut canvas = Canvas::new(
            &mut scene,
            &mut labels,
            &pal,
            viewport,
            focused,
            hovered,
            pressed,
            self.effective_scale,
            true,
        )
        .with_shared_icon_atlas(view.icon_atlas_mut())
        .with_high_contrast(high_contrast);

        let full = Rect::new(0.0, 0.0, viewport.0, viewport.1);
        let bg_fill = if self.kind == StandaloneDemoKind::WindowChrome
            && self.backdrop != WindowBackdropMaterial::None
            && backdrop_active
        {
            0
        } else {
            pal.background
        };
        if bg_fill != 0 {
            canvas.rect(full, 0.0, bg_fill, 0, 0.0, 0.0);
        }

        // 1. 顶部无边框自绘标题栏
        self.draw_title_bar(&mut canvas, viewport.0);

        // 2. 左侧交互引导栏
        let body_y = TITLE_BAR_H;
        let body_h = (viewport.1 - body_y).max(120.0);
        let sidebar_w = GUIDE_SIDEBAR_W.min((viewport.0 * 0.34).max(220.0));
        let sidebar_rect = Rect::new(0.0, body_y, sidebar_w, body_h);
        self.draw_guide_sidebar(&mut canvas, sidebar_rect);

        // 3. 右侧独立交互舞台
        let stage_rect = Rect::new(
            sidebar_w + STAGE_PAD,
            body_y + STAGE_PAD,
            (viewport.0 - sidebar_w - STAGE_PAD * 2.0).max(240.0),
            (body_h - STAGE_PAD * 2.0).max(160.0),
        );
        match self.kind {
            StandaloneDemoKind::MultiWindow => {
                self.draw_multi_window_stage(&mut canvas, stage_rect)
            }
            StandaloneDemoKind::Workbench => self.draw_workbench_stage(&mut canvas, stage_rect),
            StandaloneDemoKind::Docking => self.draw_docking_stage(&mut canvas, stage_rect),
            StandaloneDemoKind::WindowChrome => {
                self.draw_window_chrome_stage(&mut canvas, stage_rect, backdrop_active);
            }
        }

        let output = canvas.finish();
        self.labels = Some(labels);
        self.scene = scene;
        self.regions = output.regions;
        self.focus_order = output.focus_order;
        self.semantics = output.semantics;
        self.node_spans = output.node_spans;
    }

    fn draw_title_bar(&self, canvas: &mut Canvas<'_>, width: f32) {
        let pal = *canvas.palette;
        let bar = Rect::new(0.0, 0.0, width, TITLE_BAR_H);
        canvas.rect(bar, 0.0, pal.header_bg, 0, 0.0, 0.0);
        canvas.divider(0.0, TITLE_BAR_H - 1.0, width);

        // 品牌角标与演示标题
        let badge_rect = Rect::new(12.0, 8.0, 24.0, 24.0);
        widgets::brand_badge(canvas, badge_rect, "U");
        let title_text = self.kind.title(self.locale);
        canvas.text(
            title_text,
            Rect::new(44.0, 0.0, (width - 320.0).max(120.0), TITLE_BAR_H),
            13.5,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );

        let win_meta = format!("| Win #{}", self.window_seq);
        let title_w = canvas.labels.measure(title_text, 13.5).x;
        let meta_x = (52.0 + title_w).min((width - 320.0).max(160.0));
        canvas.text(
            &win_meta,
            Rect::new(meta_x, 0.0, 80.0, TITLE_BAR_H),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        // 右侧快捷切换 + Win11 三键控制
        let close_rect = Rect::new(width - 44.0, 4.0, 38.0, 32.0);
        let max_rect = Rect::new(width - 84.0, 4.0, 38.0, 32.0);
        let min_rect = Rect::new(width - 124.0, 4.0, 38.0, 32.0);
        let theme_rect = Rect::new(width - 196.0, 6.0, 64.0, 28.0);
        let lang_rect = Rect::new(width - 252.0, 6.0, 50.0, 28.0);

        widgets::button(
            canvas,
            NODE_TOGGLE_LOCALE,
            lang_rect,
            if self.locale.is_zh() { "EN" } else { "中文" },
            ButtonVariant::Subtle,
            true,
        );
        widgets::button(
            canvas,
            NODE_TOGGLE_THEME,
            theme_rect,
            if self.dark {
                if self.locale.is_zh() {
                    "浅色"
                } else {
                    "Light"
                }
            } else if self.locale.is_zh() {
                "深色"
            } else {
                "Dark"
            },
            ButtonVariant::Subtle,
            true,
        );
        widgets::icon_button(
            canvas,
            NODE_MINIMIZE,
            min_rect,
            FluentIcon::Minimize,
            if self.locale.is_zh() {
                "最小化"
            } else {
                "Minimize"
            },
            false,
        );
        widgets::icon_button(
            canvas,
            NODE_MAXIMIZE,
            max_rect,
            if self.window_maximized {
                FluentIcon::Restore
            } else {
                FluentIcon::Maximize
            },
            if self.window_maximized {
                if self.locale.is_zh() {
                    "还原"
                } else {
                    "Restore"
                }
            } else if self.locale.is_zh() {
                "最大化"
            } else {
                "Maximize"
            },
            false,
        );
        widgets::icon_button(
            canvas,
            NODE_CLOSE,
            close_rect,
            FluentIcon::Close,
            if self.locale.is_zh() {
                "关闭"
            } else {
                "Close"
            },
            false,
        );
    }

    fn draw_guide_sidebar(&self, canvas: &mut Canvas<'_>, rect: Rect) {
        let pal = *canvas.palette;
        let zh = self.locale.is_zh();
        canvas.rect(rect, 0.0, pal.card_bg, 0, 0.0, 0.0);
        canvas.rect(
            Rect::new(rect.max().x - 1.0, rect.origin.y, 1.0, rect.size.y),
            0.0,
            pal.divider,
            0,
            0.0,
            0.0,
        );
        canvas.begin_clip(rect);

        let pad = 14.0;
        let inner_w = (rect.size.x - pad * 2.0).max(160.0);
        let mut y = rect.origin.y + pad;

        // 1. 这是什么 / What is this
        canvas.text(
            if zh {
                "交互体验引导"
            } else {
                "Interactive Guide"
            },
            Rect::new(rect.origin.x + pad, y, inner_w, 20.0),
            13.5,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        y += 24.0;
        let summary_box = canvas.text_wrapped(
            self.kind.summary(self.locale),
            Rect::new(rect.origin.x + pad, y, inner_w, 72.0),
            12.0,
            pal.text_muted,
        );
        y = (summary_box.max().y + 12.0).max(y + 52.0);
        canvas.divider(rect.origin.x + pad, y, inner_w);
        y += 12.0;

        // 2. 分步体验清单（自动勾选）
        let progress = format!("{}/4", self.completed_steps());
        canvas.text(
            if zh {
                "体验任务清单"
            } else {
                "Try These Steps"
            },
            Rect::new(rect.origin.x + pad, y, inner_w - 48.0, 20.0),
            12.5,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        canvas.text(
            &progress,
            Rect::new(rect.max().x - pad - 44.0, y, 44.0, 20.0),
            12.0,
            if self.completed_steps() == 4 {
                pal.success
            } else {
                pal.text_muted
            },
            AlignX::End,
            AlignY::Center,
        );
        y += 26.0;

        for (i, step) in self.kind.guide_steps(self.locale).iter().enumerate() {
            let done = self.checklist.get(i).copied().unwrap_or(false);
            let row = Rect::new(rect.origin.x + pad, y, inner_w, 34.0);
            canvas.rect(row, 4.0, pal.surface, pal.card_border, 1.0, 0.0);
            let mark_rect = Rect::new(row.origin.x + 8.0, row.origin.y + 8.0, 18.0, 18.0);
            canvas.rect(
                mark_rect,
                4.0,
                if done { pal.success } else { pal.card_bg },
                if done { pal.success } else { pal.card_border },
                1.0,
                0.0,
            );
            if done {
                widgets::icon(
                    canvas,
                    FluentIcon::Check,
                    mark_rect,
                    pal.on_primary,
                    pal.success,
                );
            } else {
                let num = format!("{}", i + 1);
                canvas.text(
                    &num,
                    mark_rect,
                    12.0,
                    pal.text_muted,
                    AlignX::Center,
                    AlignY::Center,
                );
            }
            canvas.text_elided(
                step,
                Rect::new(row.origin.x + 32.0, row.origin.y, inner_w - 40.0, 34.0),
                12.0,
                if done { pal.text } else { pal.text_muted },
                AlignX::Start,
                AlignY::Center,
            );
            y += 40.0;
        }

        // 3. 快捷动作按钮
        y += 4.0;
        let btn_w = (inner_w - 8.0) * 0.5;
        widgets::button(
            canvas,
            NODE_OPEN_PEER,
            Rect::new(rect.origin.x + pad, y, btn_w, 32.0),
            if zh { "再开一扇窗" } else { "New Window" },
            ButtonVariant::Primary,
            true,
        );
        widgets::button(
            canvas,
            NODE_RESET_DEMO,
            Rect::new(rect.origin.x + pad + btn_w + 8.0, y, btn_w, 32.0),
            if zh { "重置演示" } else { "Reset Demo" },
            ButtonVariant::Secondary,
            true,
        );
        y += 44.0;
        canvas.divider(rect.origin.x + pad, y, inner_w);
        y += 10.0;

        // 4. 实时事件回显
        canvas.text(
            if zh {
                "实时事件回显"
            } else {
                "Live Event Echo"
            },
            Rect::new(rect.origin.x + pad, y, inner_w, 18.0),
            12.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        y += 22.0;
        for entry in self.event_log.iter().take(6) {
            if y + 18.0 > rect.max().y - 8.0 {
                break;
            }
            canvas.text_elided(
                entry,
                Rect::new(rect.origin.x + pad, y, inner_w, 17.0),
                12.0,
                pal.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
            y += 18.0;
        }

        canvas.end_clip();
    }

    fn draw_multi_window_stage(&self, canvas: &mut Canvas<'_>, stage: Rect) {
        let pal = *canvas.palette;
        let zh = self.locale.is_zh();
        let mut y = stage.origin.y;

        // 顶部遥测指标卡（3 列）
        let card_gap = 12.0;
        let card_w = ((stage.size.x - card_gap * 2.0) / 3.0).max(120.0);
        let card_h = 84.0;
        let metrics = [
            (
                if zh {
                    "当前窗口标识"
                } else {
                    "Window ID"
                },
                format!("#{}", self.window_seq),
                format!(
                    "{}x{}",
                    self.last_viewport.0.round() as u32,
                    self.last_viewport.1.round() as u32
                ),
            ),
            (
                if zh {
                    "活跃演示窗口数"
                } else {
                    "Open Windows"
                },
                format!("{}", self.hub.open_window_count()),
                if zh {
                    "共享同一 VkDevice".to_string()
                } else {
                    "Shared VkDevice".to_string()
                },
            ),
            (
                if zh {
                    "跨窗共享计数"
                } else {
                    "Shared Counter"
                },
                format!("{}", self.hub.collab_counter()),
                format!("rev #{}", self.hub.revision()),
            ),
        ];
        for (i, (label, val, sub)) in metrics.iter().enumerate() {
            let cell = Rect::new(
                stage.origin.x + i as f32 * (card_w + card_gap),
                y,
                card_w,
                card_h,
            );
            canvas.rect(cell, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
            canvas.text(
                label,
                Rect::new(
                    cell.origin.x + 14.0,
                    cell.origin.y + 10.0,
                    card_w - 28.0,
                    16.0,
                ),
                12.0,
                pal.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
            canvas.text(
                val,
                Rect::new(
                    cell.origin.x + 14.0,
                    cell.origin.y + 30.0,
                    card_w - 28.0,
                    28.0,
                ),
                22.0,
                pal.primary,
                AlignX::Start,
                AlignY::Center,
            );
            canvas.text(
                sub,
                Rect::new(
                    cell.origin.x + 14.0,
                    cell.origin.y + 60.0,
                    card_w - 28.0,
                    16.0,
                ),
                12.0,
                pal.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        }
        y += card_h + 16.0;

        // 实时同步操作条
        let action_card = Rect::new(stage.origin.x, y, stage.size.x, 76.0);
        canvas.rect(action_card, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let btn_y = action_card.origin.y + 20.0;
        let mut bx = action_card.origin.x + 16.0;
        widgets::button(
            canvas,
            NODE_MW_INC,
            Rect::new(bx, btn_y, 92.0, 36.0),
            "+1 Sync",
            ButtonVariant::Secondary,
            true,
        );
        bx += 102.0;
        widgets::button(
            canvas,
            NODE_MW_DEC,
            Rect::new(bx, btn_y, 92.0, 36.0),
            "-1 Sync",
            ButtonVariant::Secondary,
            true,
        );
        bx += 102.0;
        widgets::button(
            canvas,
            NODE_MW_BROADCAST,
            Rect::new(bx, btn_y, 152.0, 36.0),
            if zh {
                "发送跨窗广播"
            } else {
                "Broadcast Ping"
            },
            ButtonVariant::Secondary,
            true,
        );
        bx += 162.0;
        widgets::button(
            canvas,
            NODE_MW_SPAWN,
            Rect::new(bx, btn_y, 164.0, 36.0),
            if zh {
                "再开一扇协作窗"
            } else {
                "Spawn Peer Window"
            },
            ButtonVariant::Primary,
            true,
        );
        y += 92.0;

        // 跨窗广播消息流面板
        let feed_h = (stage.max().y - y).max(120.0);
        let feed = Rect::new(stage.origin.x, y, stage.size.x, feed_h);
        canvas.rect(feed, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        canvas.begin_clip(feed);
        canvas.text(
            if zh {
                "跨窗口实时广播日志（所有协作窗同步更新）"
            } else {
                "Cross-Window Broadcast Feed (Live Across All Peer Windows)"
            },
            Rect::new(
                feed.origin.x + 16.0,
                feed.origin.y + 12.0,
                feed.size.x - 32.0,
                20.0,
            ),
            12.5,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let messages = self.hub.collab_messages();
        let mut my = feed.origin.y + 42.0;
        if messages.is_empty() {
            canvas.text(
                if zh {
                    "尚无广播消息 — 点击上方按钮触发跨窗同步。"
                } else {
                    "No messages yet — click any action above to broadcast across windows."
                },
                Rect::new(feed.origin.x + 16.0, my, feed.size.x - 32.0, 22.0),
                12.0,
                pal.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
        } else {
            for msg in messages.iter().rev().take(10) {
                if my + 24.0 > feed.max().y - 10.0 {
                    break;
                }
                let row = Rect::new(feed.origin.x + 14.0, my, feed.size.x - 28.0, 24.0);
                canvas.rect(row, 4.0, pal.surface, pal.card_border, 1.0, 0.0);
                canvas.text_elided(
                    msg,
                    Rect::new(row.origin.x + 10.0, row.origin.y, row.size.x - 20.0, 24.0),
                    12.0,
                    pal.text,
                    AlignX::Start,
                    AlignY::Center,
                );
                my += 28.0;
            }
        }
        canvas.end_clip();
    }

    fn draw_workbench_stage(&self, canvas: &mut Canvas<'_>, stage: Rect) {
        let pal = *canvas.palette;
        let zh = self.locale.is_zh();
        let mut y = stage.origin.y;

        // 1. 命名空间切换栏 + 工具按钮
        let bar = Rect::new(stage.origin.x, y, stage.size.x, 44.0);
        canvas.rect(bar, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let mut sx = bar.origin.x + 10.0;
        for (idx, &space_id) in self.space_ids.iter().enumerate() {
            let name = self
                .space_manager
                .space(space_id)
                .map_or("Space", |s| s.name.as_str());
            let active = space_id == self.active_space_id;
            let btn_rect = Rect::new(sx, bar.origin.y + 6.0, 88.0, 32.0);
            widgets::button(
                canvas,
                demo_node(TAG_WB_SPACE, idx as u32),
                btn_rect,
                name,
                if active {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Subtle
                },
                true,
            );
            sx += 96.0;
        }

        // 右侧：竖排切换、新窗打开空间、Undo/Redo
        let mut rx = bar.max().x - 10.0;
        let redo_enabled = self.workspace.undo_stack().can_redo();
        let undo_enabled = self.workspace.undo_stack().can_undo();
        rx -= 64.0;
        widgets::button(
            canvas,
            NODE_WB_REDO,
            Rect::new(rx, bar.origin.y + 6.0, 64.0, 32.0),
            "Redo",
            ButtonVariant::Secondary,
            redo_enabled,
        );
        rx -= 70.0;
        widgets::button(
            canvas,
            NODE_WB_UNDO,
            Rect::new(rx, bar.origin.y + 6.0, 64.0, 32.0),
            "Undo",
            ButtonVariant::Secondary,
            undo_enabled,
        );
        rx -= 124.0;
        widgets::button(
            canvas,
            NODE_WB_OPEN_NEW_WIN,
            Rect::new(rx, bar.origin.y + 6.0, 118.0, 32.0),
            if zh {
                "新窗打开空间"
            } else {
                "Open Space"
            },
            ButtonVariant::Secondary,
            true,
        );
        rx -= 114.0;
        widgets::button(
            canvas,
            NODE_WB_TOGGLE_VERT,
            Rect::new(rx, bar.origin.y + 6.0, 108.0, 32.0),
            if self.workspace.policy().vertical_tabs {
                if zh { "水平标签" } else { "Horizontal" }
            } else if zh {
                "垂直标签"
            } else {
                "Vertical"
            },
            ButtonVariant::Secondary,
            true,
        );
        y += 56.0;

        // 2. 主工作台区（支持真实 horizontal / vertical tab strip 切换）
        let wb_h = (stage.max().y - y).max(180.0);
        let wb_rect = Rect::new(stage.origin.x, y, stage.size.x, wb_h);
        canvas.rect(wb_rect, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);

        let vertical = self.workspace.policy().vertical_tabs;
        let group_id = self.workspace.focused_group_id();
        let group = self.workspace.root().find_group(group_id);
        let active_slot = group.and_then(|g| g.active_slot);

        let content_rect = if vertical {
            let strip_w = 196.0f32.min(wb_rect.size.x * 0.35);
            let strip = Rect::new(wb_rect.origin.x, wb_rect.origin.y, strip_w, wb_rect.size.y);
            canvas.rect(strip, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
            let mut ty = strip.origin.y + 10.0;
            if let Some(g) = group {
                for slot in &g.slots {
                    if ty + 34.0 > strip.max().y - 44.0 {
                        break;
                    }
                    let is_active = Some(slot.id) == active_slot;
                    let title = self.slot_title(slot);
                    let row = Rect::new(strip.origin.x + 8.0, ty, strip_w - 16.0, 30.0);
                    let tab_btn = Rect::new(row.origin.x, row.origin.y, row.size.x - 28.0, 30.0);
                    widgets::button(
                        canvas,
                        demo_node(TAG_WB_TAB, slot.id.raw() as u32),
                        tab_btn,
                        &title,
                        if is_active {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Subtle
                        },
                        true,
                    );
                    widgets::button(
                        canvas,
                        demo_node(TAG_WB_TAB_CLOSE, slot.id.raw() as u32),
                        Rect::new(row.max().x - 24.0, row.origin.y + 3.0, 24.0, 24.0),
                        "x",
                        ButtonVariant::Subtle,
                        true,
                    );
                    ty += 34.0;
                }
            }
            widgets::button(
                canvas,
                NODE_WB_ADD_TAB,
                Rect::new(strip.origin.x + 8.0, ty + 4.0, strip_w - 16.0, 30.0),
                if zh { "+ 新建标签" } else { "+ New Tab" },
                ButtonVariant::Secondary,
                true,
            );
            Rect::new(
                wb_rect.origin.x + strip_w + 12.0,
                wb_rect.origin.y + 12.0,
                (wb_rect.size.x - strip_w - 24.0).max(120.0),
                (wb_rect.size.y - 24.0).max(100.0),
            )
        } else {
            let strip = Rect::new(wb_rect.origin.x, wb_rect.origin.y, wb_rect.size.x, 42.0);
            canvas.rect(strip, 8.0, pal.surface, pal.card_border, 1.0, 0.0);
            let mut tx = strip.origin.x + 8.0;
            if let Some(g) = group {
                for slot in &g.slots {
                    if tx + 132.0 > strip.max().x - 46.0 {
                        break;
                    }
                    let is_active = Some(slot.id) == active_slot;
                    let title = self.slot_title(slot);
                    let tab_btn = Rect::new(tx, strip.origin.y + 6.0, 104.0, 30.0);
                    widgets::button(
                        canvas,
                        demo_node(TAG_WB_TAB, slot.id.raw() as u32),
                        tab_btn,
                        &title,
                        if is_active {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Subtle
                        },
                        true,
                    );
                    widgets::button(
                        canvas,
                        demo_node(TAG_WB_TAB_CLOSE, slot.id.raw() as u32),
                        Rect::new(tx + 104.0, strip.origin.y + 8.0, 24.0, 26.0),
                        "x",
                        ButtonVariant::Subtle,
                        true,
                    );
                    tx += 134.0;
                }
            }
            widgets::button(
                canvas,
                NODE_WB_ADD_TAB,
                Rect::new(tx, strip.origin.y + 6.0, 34.0, 30.0),
                "+",
                ButtonVariant::Secondary,
                true,
            );
            Rect::new(
                wb_rect.origin.x + 14.0,
                wb_rect.origin.y + 54.0,
                (wb_rect.size.x - 28.0).max(120.0),
                (wb_rect.size.y - 68.0).max(100.0),
            )
        };

        // 活动标签页内容画布
        canvas.rect(content_rect, 8.0, pal.stage_bg, pal.card_border, 1.0, 0.0);
        let active_title = group
            .and_then(|g| {
                g.active_slot
                    .and_then(|id| g.slots.iter().find(|s| s.id == id))
            })
            .map_or_else(|| "Empty".to_string(), |slot| self.slot_title(slot));
        let space_name = self
            .initial_space_label
            .as_deref()
            .or_else(|| {
                self.space_manager
                    .space(self.active_space_id)
                    .map(|s| s.name.as_str())
            })
            .unwrap_or("Design");
        let color_group_count = group.map_or(0, |g| g.color_groups.len());
        let header = format!("{space_name} / {active_title}");
        canvas.text(
            &header,
            Rect::new(
                content_rect.origin.x + 18.0,
                content_rect.origin.y + 18.0,
                content_rect.size.x - 36.0,
                26.0,
            ),
            18.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let stats = format!(
            "Leaf tabs: {} | Color groups: {} | Strip: {} | Spaces: {}",
            self.workspace.total_leaf_tab_count(),
            color_group_count,
            if vertical { "Vertical" } else { "Horizontal" },
            self.space_manager.spaces().len()
        );
        canvas.text(
            &stats,
            Rect::new(
                content_rect.origin.x + 18.0,
                content_rect.origin.y + 52.0,
                content_rect.size.x - 36.0,
                20.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );
    }

    fn draw_docking_stage(&mut self, canvas: &mut Canvas<'_>, stage: Rect) {
        let pal = *canvas.palette;
        let zh = self.locale.is_zh();

        // 若本窗口是撕出的独立标签窗口，展示专属撕出内容与「合回原工作区」主按钮
        if let Some(tab) = self.detached_tab.clone() {
            canvas.rect(stage, 8.0, pal.card_bg, pal.primary, 1.5, 0.0);
            canvas.text(
                if zh {
                    "已从主工作区撕出的独立标签窗口"
                } else {
                    "Detached Tab Window (Torn Out from Docking Workspace)"
                },
                Rect::new(
                    stage.origin.x + 20.0,
                    stage.origin.y + 20.0,
                    stage.size.x - 40.0,
                    22.0,
                ),
                12.0,
                pal.primary,
                AlignX::Start,
                AlignY::Center,
            );
            canvas.text(
                &tab.title,
                Rect::new(
                    stage.origin.x + 20.0,
                    stage.origin.y + 52.0,
                    stage.size.x - 40.0,
                    32.0,
                ),
                24.0,
                pal.text,
                AlignX::Start,
                AlignY::Center,
            );
            canvas.text(
                &tab.subtitle,
                Rect::new(
                    stage.origin.x + 20.0,
                    stage.origin.y + 92.0,
                    stage.size.x - 40.0,
                    24.0,
                ),
                13.0,
                pal.text_muted,
                AlignX::Start,
                AlignY::Center,
            );
            widgets::button(
                canvas,
                NODE_DOCK_RETURN,
                Rect::new(stage.origin.x + 20.0, stage.origin.y + 136.0, 220.0, 40.0),
                if zh {
                    "合回原工作区"
                } else {
                    "Dock Back to Main Workspace"
                },
                ButtonVariant::Primary,
                true,
            );
            return;
        }

        let mut y = stage.origin.y;
        // 顶部停靠热区预览与撕出工具条
        let bar = Rect::new(stage.origin.x, y, stage.size.x, 44.0);
        canvas.rect(bar, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let mut zx = bar.origin.x + 10.0;
        for (i, zone) in DockPreviewZone::ALL.iter().copied().enumerate() {
            let w = if zone == DockPreviewZone::CenterMerge {
                104.0
            } else {
                64.0
            };
            widgets::button(
                canvas,
                demo_node(TAG_DOCK_ZONE, i as u32),
                Rect::new(zx, bar.origin.y + 6.0, w, 32.0),
                zone.label(self.locale),
                if self.dock_preview_zone == zone {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Subtle
                },
                true,
            );
            zx += w + 6.0;
        }
        widgets::button(
            canvas,
            NODE_DOCK_TEAR_OUT,
            Rect::new(bar.max().x - 166.0, bar.origin.y + 6.0, 156.0, 32.0),
            if zh {
                "撕出为独立窗口"
            } else {
                "Tear Out Tab"
            },
            ButtonVariant::Primary,
            self.dock_left_tabs.len() > 1,
        );
        y += 56.0;

        // 可拖拽双窗格容器
        let panes_rect = Rect::new(
            stage.origin.x,
            y,
            stage.size.x,
            (stage.max().y - y).max(180.0),
        );
        self.splitter_track = panes_rect;
        let splitter_w = SPLIT_HANDLE;
        let left_w = ((panes_rect.size.x - splitter_w) * self.dock_split_ratio).max(140.0);
        let right_x = panes_rect.origin.x + left_w + splitter_w;
        let right_w = (panes_rect.max().x - right_x).max(140.0);

        let left_pane = Rect::new(
            panes_rect.origin.x,
            panes_rect.origin.y,
            left_w,
            panes_rect.size.y,
        );
        let splitter_rect = Rect::new(
            panes_rect.origin.x + left_w,
            panes_rect.origin.y,
            splitter_w,
            panes_rect.size.y,
        );
        let right_pane = Rect::new(right_x, panes_rect.origin.y, right_w, panes_rect.size.y);

        // 左窗格
        canvas.rect(left_pane, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let mut ltx = left_pane.origin.x + 8.0;
        for (i, tab) in self.dock_left_tabs.iter().enumerate() {
            if ltx + 104.0 > left_pane.max().x - 8.0 {
                break;
            }
            widgets::button(
                canvas,
                demo_node(TAG_DOCK_LEFT_TAB, i as u32),
                Rect::new(ltx, left_pane.origin.y + 8.0, 100.0, 28.0),
                &tab.title,
                if i == self.dock_active_left {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Subtle
                },
                true,
            );
            ltx += 106.0;
        }
        if let Some(active) = self.dock_left_tabs.get(self.dock_active_left) {
            canvas.text(
                &active.title,
                Rect::new(
                    left_pane.origin.x + 16.0,
                    left_pane.origin.y + 52.0,
                    left_pane.size.x - 32.0,
                    24.0,
                ),
                16.0,
                pal.text,
                AlignX::Start,
                AlignY::Center,
            );
            canvas.text_wrapped(
                &active.subtitle,
                Rect::new(
                    left_pane.origin.x + 16.0,
                    left_pane.origin.y + 84.0,
                    left_pane.size.x - 32.0,
                    60.0,
                ),
                12.0,
                pal.text_muted,
            );
        }
        let ratio_text = format!(
            "Split: {:.0}% / {:.0}% | Torn-out: {}",
            self.dock_split_ratio * 100.0,
            (1.0 - self.dock_split_ratio) * 100.0,
            self.hub.transferred_tabs().len()
        );
        canvas.text(
            &ratio_text,
            Rect::new(
                left_pane.origin.x + 16.0,
                left_pane.max().y - 30.0,
                left_pane.size.x - 32.0,
                20.0,
            ),
            12.0,
            pal.text_muted,
            AlignX::Start,
            AlignY::Center,
        );

        // 中轴可拖拽分隔条：统一委托至官方 emit_splitter_bar（8.0px 热区、Center 对齐、Dots 抓手）
        let percent = (self.dock_split_ratio * 100.0).round();
        let splitter_desc = SplitterBarDesc::horizontal(splitter_rect)
            .with_align(SplitterLineAlign::Center)
            .with_grip_style(SplitGripStyle::Dots)
            .with_idle_visible(true)
            .with_z(canvas.z())
            .with_a11y_label("Resize Split Panes")
            .with_numeric_range(
                f64::from(percent),
                f64::from(DOCK_SPLIT_MIN_RATIO * 100.0),
                f64::from(DOCK_SPLIT_MAX_RATIO * 100.0),
                Some(f64::from(DOCK_SPLIT_STEP_RATIO * 100.0)),
            )
            .with_value_text(format!("{percent:.0}%"));
        let splitter_state = SplitterBarState {
            dragging: self.dragging_splitter,
            snapped: self.dragging_splitter && self.splitter_snapped,
            drag_origin: self.splitter_drag_origin,
        };
        let splitter_control = canvas.control_state(NODE_DOCK_SPLITTER, false, false);
        let splitter_out = emit_splitter_bar(
            NODE_DOCK_SPLITTER,
            &splitter_desc,
            splitter_state,
            splitter_control,
            SplitterBarTokens::standard(),
        );
        canvas.control_output(NODE_DOCK_SPLITTER, &splitter_out);

        // 右窗格 + 停靠热区可视化预览覆层
        canvas.rect(right_pane, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let mut rtx = right_pane.origin.x + 8.0;
        for (i, tab) in self.dock_right_tabs.iter().enumerate() {
            if rtx + 104.0 > right_pane.max().x - 8.0 {
                break;
            }
            widgets::button(
                canvas,
                demo_node(TAG_DOCK_RIGHT_TAB, i as u32),
                Rect::new(rtx, right_pane.origin.y + 8.0, 100.0, 28.0),
                &tab.title,
                if i == self.dock_active_right {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Subtle
                },
                true,
            );
            rtx += 106.0;
        }
        let preview_bounds = Rect::new(
            right_pane.origin.x + 12.0,
            right_pane.origin.y + 46.0,
            (right_pane.size.x - 24.0).max(80.0),
            (right_pane.size.y - 58.0).max(80.0),
        );
        let overlay = match self.dock_preview_zone {
            DockPreviewZone::Left => Rect::new(
                preview_bounds.origin.x,
                preview_bounds.origin.y,
                preview_bounds.size.x * 0.5,
                preview_bounds.size.y,
            ),
            DockPreviewZone::Right => Rect::new(
                preview_bounds.origin.x + preview_bounds.size.x * 0.5,
                preview_bounds.origin.y,
                preview_bounds.size.x * 0.5,
                preview_bounds.size.y,
            ),
            DockPreviewZone::Top => Rect::new(
                preview_bounds.origin.x,
                preview_bounds.origin.y,
                preview_bounds.size.x,
                preview_bounds.size.y * 0.5,
            ),
            DockPreviewZone::Bottom => Rect::new(
                preview_bounds.origin.x,
                preview_bounds.origin.y + preview_bounds.size.y * 0.5,
                preview_bounds.size.x,
                preview_bounds.size.y * 0.5,
            ),
            DockPreviewZone::CenterMerge => preview_bounds,
        };
        canvas.rect(overlay, 8.0, pal.primary_soft, pal.primary, 1.5, 0.0);
        let overlay_label = format!(
            "{}: {}",
            if zh {
                "停靠预览热区"
            } else {
                "Dock Target Preview"
            },
            self.dock_preview_zone.label(self.locale)
        );
        canvas.text(
            &overlay_label,
            overlay,
            12.5,
            pal.primary,
            AlignX::Center,
            AlignY::Center,
        );
    }

    fn draw_window_chrome_stage(
        &self,
        canvas: &mut Canvas<'_>,
        stage: Rect,
        backdrop_active: bool,
    ) {
        let pal = *canvas.palette;
        let zh = self.locale.is_zh();
        let mut y = stage.origin.y;

        // 后景材质实时切换卡片
        let mat_card = Rect::new(stage.origin.x, y, stage.size.x, 112.0);
        canvas.rect(mat_card, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        canvas.text(
            if zh {
                "窗口系统后景材质（实时切换）"
            } else {
                "Live Window Backdrop Material"
            },
            Rect::new(
                mat_card.origin.x + 16.0,
                mat_card.origin.y + 12.0,
                mat_card.size.x - 32.0,
                22.0,
            ),
            14.0,
            pal.text,
            AlignX::Start,
            AlignY::Center,
        );
        let btn_y = mat_card.origin.y + 48.0;
        let mut bx = mat_card.origin.x + 16.0;
        let mats = [
            (NODE_CHROME_MICA, "Mica", WindowBackdropMaterial::Mica),
            (
                NODE_CHROME_ACRYLIC,
                "Acrylic",
                WindowBackdropMaterial::Acrylic,
            ),
            (NODE_CHROME_SOLID, "Solid", WindowBackdropMaterial::None),
        ];
        for (node, label, mat) in mats {
            widgets::button(
                canvas,
                node,
                Rect::new(bx, btn_y, 112.0, 36.0),
                label,
                if self.backdrop == mat {
                    ButtonVariant::Secondary
                } else {
                    ButtonVariant::Subtle
                },
                true,
            );
            bx += 124.0;
        }
        widgets::button(
            canvas,
            NODE_CHROME_TOGGLE_MAX,
            Rect::new(bx, btn_y, 156.0, 36.0),
            if self.window_maximized {
                if zh { "还原窗口" } else { "Restore Window" }
            } else if zh {
                "最大化窗口"
            } else {
                "Maximize Window"
            },
            ButtonVariant::Secondary,
            true,
        );
        y += 126.0;

        // 实时窗口遥测卡片
        let tel_card = Rect::new(
            stage.origin.x,
            y,
            stage.size.x,
            (stage.max().y - y).max(140.0),
        );
        canvas.rect(tel_card, 8.0, pal.card_bg, pal.card_border, 1.0, 0.0);
        let rows = [
            format!(
                "Viewport: {} x {} dp (scale {:.2}x)",
                self.last_viewport.0.round() as u32,
                self.last_viewport.1.round() as u32,
                self.effective_scale
            ),
            format!(
                "Chrome: Frameless Custom TitleBar ({}dp) | Maximized: {}",
                TITLE_BAR_H as u32, self.window_maximized
            ),
            format!(
                "Backdrop: {:?} | Native Surface Active: {}",
                self.backdrop, backdrop_active
            ),
            format!(
                "Theme: {} | TitleBar Drag Triggers: {}",
                if self.dark { "Dark" } else { "Light" },
                self.chrome_drag_count
            ),
        ];
        let mut ry = tel_card.origin.y + 18.0;
        for row in rows {
            canvas.text(
                &row,
                Rect::new(tel_card.origin.x + 18.0, ry, tel_card.size.x - 36.0, 24.0),
                12.5,
                pal.text,
                AlignX::Start,
                AlignY::Center,
            );
            ry += 30.0;
        }
    }

    fn slot_title(&self, slot: &unbound_workspace::TabSlot) -> String {
        if let Some(custom) = &slot.custom_title {
            return custom.clone();
        }
        match &slot.kind {
            TabSlotKind::Page(cid) => self
                .tab_titles
                .get(&cid.raw())
                .cloned()
                .unwrap_or_else(|| format!("Page {}", cid.raw())),
            TabSlotKind::Nested(_) => "Nested Workbench".to_string(),
        }
    }
}

impl Application for StandaloneDemoApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        ctx.theme = crate::theme::from_dark(self.dark);
        ctx.set_locale_enum(self.locale);
        self.effective_scale = ctx.effective_scale();
        if self.backdrop != WindowBackdropMaterial::None {
            ctx.set_backdrop(Some(self.backdrop));
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        self.window_maximized = ctx.window_maximized;
        self.effective_scale = ctx.effective_scale();
        let mut dirty = DirtyFlags::NONE;

        match event {
            AppEvent::Click { node, .. } => {
                self.handle_click(node, ctx);
                dirty = DirtyFlags::LAYOUT;
            }
            AppEvent::DoubleClick { node, pos } => {
                if node == NODE_DOCK_SPLITTER && self.kind == StandaloneDemoKind::Docking {
                    self.reset_dock_splitter();
                    dirty = DirtyFlags::LAYOUT;
                } else if node == 0 && pos.y < TITLE_BAR_H {
                    self.window_maximized = !self.window_maximized;
                    ctx.push_window_command(WindowCommand::ToggleMaximize);
                    if self.kind == StandaloneDemoKind::WindowChrome {
                        self.complete_step(1);
                    }
                    self.push_log("TitleBar: Double-click toggle maximize");
                    dirty = DirtyFlags::LAYOUT;
                }
            }
            AppEvent::PointerDown {
                pos,
                target,
                button,
                click_count,
            } => {
                if button == PointerButton::Left {
                    if target == Some(NODE_DOCK_SPLITTER) {
                        if click_count >= 2 {
                            self.reset_dock_splitter();
                        } else {
                            self.dragging_splitter = true;
                            self.splitter_drag_origin = Some(pos.x);
                            self.update_splitter_from_x(pos.x);
                        }
                        dirty = DirtyFlags::LAYOUT;
                    } else if target.is_none() && pos.y < TITLE_BAR_H {
                        ctx.push_window_command(WindowCommand::StartDrag);
                        self.chrome_drag_count = self.chrome_drag_count.saturating_add(1);
                        if self.kind == StandaloneDemoKind::WindowChrome {
                            self.complete_step(2);
                        }
                        self.push_log("TitleBar: Start native window drag");
                        dirty = DirtyFlags::PAINT;
                    }
                }
            }
            AppEvent::DragStart { pos, .. } | AppEvent::Drag { pos, .. } => {
                if self.dragging_splitter {
                    self.update_splitter_from_x(pos.x);
                    dirty = DirtyFlags::LAYOUT;
                }
            }
            AppEvent::PointerUp {
                button: PointerButton::Left,
                ..
            }
            | AppEvent::DragEnd {
                button: PointerButton::Left,
                ..
            } => {
                if self.dragging_splitter {
                    self.dragging_splitter = false;
                    self.splitter_snapped = false;
                    self.splitter_drag_origin = None;
                    self.push_log(format!(
                        "Splitter -> {:.0}% / {:.0}%",
                        self.dock_split_ratio * 100.0,
                        (1.0 - self.dock_split_ratio) * 100.0
                    ));
                    dirty = DirtyFlags::LAYOUT;
                }
            }
            AppEvent::Resize { size } => {
                ctx.viewport = size;
                dirty = DirtyFlags::LAYOUT;
            }
            AppEvent::Theme { kind } => {
                self.dark = kind == ThemeKind::Dark;
                dirty = DirtyFlags::PAINT;
            }
            AppEvent::LocaleChanged { locale } => {
                self.locale = Locale::from_tag(&locale);
                ctx.set_locale_enum(self.locale);
                dirty = DirtyFlags::LAYOUT;
            }
            AppEvent::Key {
                key,
                pressed: true,
                modifiers,
            } => {
                if self.kind == StandaloneDemoKind::Workbench && modifiers.ctrl {
                    match key {
                        AppKey::Character('z' | 'Z') | AppKey::Undo
                            if self.workspace.undo_topology().is_ok() =>
                        {
                            self.complete_step(3);
                            self.push_log("Shortcut: Topology Undo");
                            dirty = DirtyFlags::LAYOUT;
                        }
                        AppKey::Character('y' | 'Y') | AppKey::Redo
                            if self.workspace.redo_topology().is_ok() =>
                        {
                            self.complete_step(3);
                            self.push_log("Shortcut: Topology Redo");
                            dirty = DirtyFlags::LAYOUT;
                        }
                        _ => {}
                    }
                } else if self.kind == StandaloneDemoKind::Docking
                    && ctx.focused_raw() == Some(NODE_DOCK_SPLITTER)
                {
                    match key {
                        AppKey::Left => {
                            if self.nudge_dock_splitter(-DOCK_SPLIT_STEP_RATIO) {
                                dirty = DirtyFlags::LAYOUT;
                            }
                        }
                        AppKey::Right => {
                            if self.nudge_dock_splitter(DOCK_SPLIT_STEP_RATIO) {
                                dirty = DirtyFlags::LAYOUT;
                            }
                        }
                        _ => {}
                    }
                }
            }
            AppEvent::A11y { target, action, .. } => {
                if self.kind == StandaloneDemoKind::Docking && target == NODE_DOCK_SPLITTER {
                    match action {
                        A11yAction::Increment => {
                            if self.nudge_dock_splitter(DOCK_SPLIT_STEP_RATIO) {
                                dirty = DirtyFlags::LAYOUT;
                            }
                        }
                        A11yAction::Decrement => {
                            if self.nudge_dock_splitter(-DOCK_SPLIT_STEP_RATIO) {
                                dirty = DirtyFlags::LAYOUT;
                            }
                        }
                        _ => {}
                    }
                }
            }
            AppEvent::Tick { .. } if self.poll_hub_sync() => {
                dirty = DirtyFlags::LAYOUT;
            }
            _ => {}
        }

        if self.poll_hub_sync() {
            dirty |= DirtyFlags::LAYOUT;
        }
        EventOutcome::new(dirty)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let _ = self.poll_hub_sync();
        view.set_devtools_top_inset(TITLE_BAR_H);
        let viewport = (view.ctx.viewport.x.max(1.0), view.ctx.viewport.y.max(1.0));
        self.window_maximized = view.ctx.window_maximized;
        self.rebuild_scene(viewport, view);

        let collector = view.collector();
        collector.append_scene(
            &self.scene.primitives,
            &self.scene.transforms,
            &self.scene.clips,
            &self.scene.payloads,
        );
        collector.regions.extend_from_slice(&self.regions);
        for &focus_id in &self.focus_order {
            collector.push_focus_node(unbound_input::FocusNode::new(unbound_input::FocusId::new(
                focus_id,
            )));
        }
        collector
            .node_spans
            .extend(self.node_spans.iter().map(|(k, v)| (*k, *v)));
        collector.semantics = self.semantics.clone();

        if let Some(labels) = self.labels.as_mut() {
            let glyph_uploads = labels.cache.take_updates().into_iter().map(|update| {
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
                    data: update.data,
                }
            });
            view.push_atlas_uploads(glyph_uploads);
        }
    }
}

fn build_initial_workbench(
    window_seq: u64,
) -> (
    Workspace,
    WorkspaceSpaceManager,
    WorkspaceSpaceId,
    Vec<WorkspaceSpaceId>,
    FxHashMap<u64, String>,
    u64,
) {
    let policy = WorkspacePolicy::default();
    let mut workspace = Workspace::new(
        WorkspaceWindowId::new(window_seq),
        true,
        ContentId::new(1),
        policy.clone(),
    );
    let mut titles = FxHashMap::default();
    titles.insert(1, "Tokens.fig".to_string());
    titles.insert(2, "Canvas.ui".to_string());
    titles.insert(3, "Preview.png".to_string());
    titles.insert(10, "main.rs".to_string());
    titles.insert(11, "runtime.rs".to_string());
    titles.insert(20, "GPU Trace".to_string());

    let group_id = workspace.focused_group_id();
    let s2 = workspace.add_tab(group_id, ContentId::new(2), false).ok();
    let s3 = workspace.add_tab(group_id, ContentId::new(3), false).ok();
    if let (Some(slot2), Some(slot3)) = (s2, s3) {
        let _ =
            workspace.create_color_group(group_id, &[slot2, slot3], "UI Kit", TabGroupColor::Blue);
    }

    let mut manager = WorkspaceSpaceManager::new(WorkspaceWindowId::new(window_seq), &workspace);
    let design_id = manager.default_space_id();
    let _ = manager.rename_space(design_id, "Design");
    let _ = manager.set_space_icon(design_id, WorkspaceSpaceIcon::Layers);

    let mut space_ids = vec![design_id];
    if let Ok(code_id) = manager.create_space_with_default_tab(
        "Code",
        WorkspaceSpaceIcon::Code,
        TabGroupColor::Teal,
        ContentId::new(10),
        &policy,
    ) {
        space_ids.push(code_id);
    }
    if let Ok(debug_id) = manager.create_space_with_default_tab(
        "Debug",
        WorkspaceSpaceIcon::Sparkles,
        TabGroupColor::Purple,
        ContentId::new(20),
        &policy,
    ) {
        space_ids.push(debug_id);
    }
    let _ = manager.save_active_space_snapshot(
        &workspace,
        &ClosedTabHistory::default(),
        BTreeMap::new(),
    );

    (workspace, manager, design_id, space_ids, titles, 30)
}

fn build_initial_docking_tabs() -> (Vec<TransferredTab>, Vec<TransferredTab>) {
    let left = vec![
        TransferredTab {
            id: 1,
            title: "Inspector".to_string(),
            subtitle: "Live layout tree & GPU primitive telemetry pane.".to_string(),
            accent_index: 0,
        },
        TransferredTab {
            id: 2,
            title: "Timeline".to_string(),
            subtitle: "Frame pacing & spring animation curve debugger.".to_string(),
            accent_index: 1,
        },
        TransferredTab {
            id: 3,
            title: "Assets".to_string(),
            subtitle: "MTSDF font cache & streaming RGBA8 atlas viewer.".to_string(),
            accent_index: 2,
        },
    ];
    let right = vec![
        TransferredTab {
            id: 10,
            title: "Viewport".to_string(),
            subtitle: "Primary docked viewport receiving live split & zone previews.".to_string(),
            accent_index: 3,
        },
        TransferredTab {
            id: 11,
            title: "Console".to_string(),
            subtitle: "Structured diagnostic output and event stream.".to_string(),
            accent_index: 0,
        },
    ];
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::{
        DemoSessionHub, DockPreviewZone, NODE_CHROME_ACRYLIC, NODE_CHROME_MICA, NODE_CHROME_SOLID,
        NODE_CHROME_TOGGLE_MAX, NODE_DOCK_RETURN, NODE_DOCK_SPLITTER, NODE_DOCK_TEAR_OUT,
        NODE_MW_BROADCAST, NODE_MW_INC, NODE_MW_SPAWN, NODE_TOGGLE_THEME, NODE_WB_ADD_TAB,
        NODE_WB_OPEN_NEW_WIN, NODE_WB_TOGGLE_VERT, NODE_WB_UNDO, StandaloneDemoApp,
        StandaloneDemoKind, TAG_DOCK_ZONE, TAG_WB_SPACE, demo_node,
    };
    use unbound_app::{AppEvent, AppRuntime, Locale, WindowBackdropMaterial, WindowCommand};
    use unbound_input::PointerButton;
    use unbound_math::Vec2;

    fn click_event(node: u64) -> AppEvent {
        AppEvent::Click {
            node,
            pos: Vec2::new(100.0, 100.0),
            count: 1,
        }
    }

    #[test]
    fn demo_kind_metadata_and_slug_round_trip() {
        for kind in StandaloneDemoKind::ALL {
            assert_eq!(StandaloneDemoKind::from_slug(kind.slug()), Some(kind));
            assert_eq!(StandaloneDemoKind::from_index(kind.index()), Some(kind));
            assert!(!kind.title(Locale::EnUs).is_empty());
            assert!(!kind.title(Locale::ZhCn).is_empty());
            assert!(!kind.summary(Locale::EnUs).is_empty());
            assert_eq!(kind.guide_steps(Locale::EnUs).len(), 4);
            assert_eq!(kind.guide_steps(Locale::ZhCn).len(), 4);
        }
        assert_eq!(
            StandaloneDemoKind::from_slug("MULTI_WINDOW"),
            Some(StandaloneDemoKind::MultiWindow)
        );
        assert_eq!(StandaloneDemoKind::from_slug("unknown"), None);
    }

    #[test]
    fn multi_window_sync_and_checklist_completion() {
        let hub = DemoSessionHub::new();
        let app_a = StandaloneDemoApp::new(
            StandaloneDemoKind::MultiWindow,
            hub.clone(),
            Locale::EnUs,
            false,
        );
        let app_b = StandaloneDemoApp::new(
            StandaloneDemoKind::MultiWindow,
            hub.clone(),
            Locale::EnUs,
            false,
        );
        let mut rt_a = AppRuntime::new(app_a, Vec2::new(980.0, 660.0));
        let mut rt_b = AppRuntime::new(app_b, Vec2::new(980.0, 660.0));
        assert_eq!(hub.open_window_count(), 2);

        rt_a.dispatch(click_event(NODE_MW_INC));
        rt_a.dispatch(click_event(NODE_MW_BROADCAST));
        rt_a.dispatch(click_event(NODE_MW_SPAWN));
        rt_a.dispatch(click_event(NODE_TOGGLE_THEME));
        assert_eq!(rt_a.app().completed_steps(), 4);
        assert_eq!(hub.collab_counter(), 1);
        assert!(hub.collab_messages().len() >= 2);
        assert!(hub.pop_launch().is_some());

        let commands = rt_a.drain_window_commands();
        assert!(
            commands
                .iter()
                .any(|cmd| matches!(cmd, WindowCommand::OpenWindow(_)))
        );

        // 协作窗 B 收到 Tick 后自动感知 hub 修订号变化并可渲染出非空图集上传。
        rt_b.dispatch(AppEvent::Tick { dt: 0.016 });
        let report = rt_b.frame(0.016);
        assert!(report.primitives > 0);
        assert!(!report.atlas_uploads.is_empty());

        drop(rt_b);
        assert_eq!(hub.open_window_count(), 1);
    }

    #[test]
    fn workbench_real_workspace_and_spaces_interactions() {
        let hub = DemoSessionHub::new();
        let app = StandaloneDemoApp::new(
            StandaloneDemoKind::Workbench,
            hub.clone(),
            Locale::ZhCn,
            false,
        );
        let mut rt = AppRuntime::new(app, Vec2::new(1120.0, 720.0));
        let _ = rt.frame(0.016);

        let before_tabs = rt.app().workspace().total_leaf_tab_count();
        rt.dispatch(click_event(NODE_WB_ADD_TAB));
        assert_eq!(rt.app().workspace().total_leaf_tab_count(), before_tabs + 1);

        rt.dispatch(click_event(NODE_WB_TOGGLE_VERT));
        assert!(rt.app().workspace().policy().vertical_tabs);

        rt.dispatch(click_event(NODE_WB_UNDO));
        assert_eq!(rt.app().workspace().total_leaf_tab_count(), before_tabs + 1);

        rt.dispatch(click_event(demo_node(TAG_WB_SPACE, 1)));
        rt.dispatch(click_event(NODE_WB_OPEN_NEW_WIN));
        assert_eq!(rt.app().completed_steps(), 4);

        let req = hub.pop_launch();
        assert!(req.is_some());
        assert_eq!(
            req.as_ref().and_then(|r| r.initial_space_name.as_deref()),
            Some("Code")
        );
    }

    #[test]
    fn docking_splitter_drag_and_tab_tear_out_return_loop() {
        let hub = DemoSessionHub::new();
        let main_app = StandaloneDemoApp::new(
            StandaloneDemoKind::Docking,
            hub.clone(),
            Locale::EnUs,
            false,
        );
        let mut main_rt = AppRuntime::new(main_app, Vec2::new(1100.0, 700.0));
        let _ = main_rt.frame(0.016);

        // 1. 拖拽分隔条改变分屏比例
        main_rt.dispatch(AppEvent::PointerDown {
            pos: Vec2::new(620.0, 300.0),
            target: Some(NODE_DOCK_SPLITTER),
            button: PointerButton::Left,
            click_count: 1,
        });
        main_rt.dispatch(AppEvent::Drag {
            node: NODE_DOCK_SPLITTER,
            pos: Vec2::new(760.0, 300.0),
            delta: Vec2::new(140.0, 0.0),
        });
        main_rt.dispatch(AppEvent::PointerUp {
            pos: Vec2::new(760.0, 300.0),
            target: Some(NODE_DOCK_SPLITTER),
            button: PointerButton::Left,
        });
        assert!(main_rt.app().dock_split_ratio() > 0.55);

        // 2. 切换停靠预览热区
        main_rt.dispatch(click_event(demo_node(TAG_DOCK_ZONE, 4)));
        assert_eq!(
            main_rt.app().dock_preview_zone(),
            DockPreviewZone::CenterMerge
        );

        // 3. 撕出当前标签到新独立窗口
        main_rt.dispatch(click_event(NODE_DOCK_TEAR_OUT));
        let req = hub
            .pop_launch()
            .expect("tear-out should enqueue launch request");
        assert!(req.initial_tab.is_some());
        assert_eq!(hub.transferred_tabs().len(), 1);

        // 4. 在撕出的新窗口点击合回主工作区
        let torn_app = StandaloneDemoApp::from_request(req, hub.clone());
        let mut torn_rt = AppRuntime::new(torn_app, Vec2::new(1100.0, 700.0));
        assert!(torn_rt.app().detached_tab().is_some());
        torn_rt.dispatch(click_event(NODE_DOCK_RETURN));
        let close_cmds = torn_rt.drain_window_commands();
        assert!(close_cmds.contains(&WindowCommand::Close));

        // 5. 撕出窗关闭后焦点回到主 Docking 窗口，触发跨窗标签回收并完成全部 4 步清单
        main_rt.dispatch(AppEvent::WindowFocused(true));
        let _ = main_rt.frame(0.016);
        assert_eq!(main_rt.app().completed_steps(), 4);
        assert!(hub.transferred_tabs().is_empty());
    }

    #[test]
    fn window_chrome_backdrop_and_maximize_interactions() {
        let hub = DemoSessionHub::new();
        let app =
            StandaloneDemoApp::new(StandaloneDemoKind::WindowChrome, hub, Locale::EnUs, false);
        let mut rt = AppRuntime::new(app, Vec2::new(960.0, 640.0));
        assert_eq!(rt.app().backdrop(), WindowBackdropMaterial::Mica);

        rt.dispatch(click_event(NODE_CHROME_ACRYLIC));
        assert_eq!(rt.app().backdrop(), WindowBackdropMaterial::Acrylic);
        rt.dispatch(click_event(NODE_CHROME_SOLID));
        assert_eq!(rt.app().backdrop(), WindowBackdropMaterial::None);
        rt.dispatch(click_event(NODE_CHROME_MICA));
        assert_eq!(rt.app().backdrop(), WindowBackdropMaterial::Mica);

        rt.dispatch(click_event(NODE_CHROME_TOGGLE_MAX));
        rt.dispatch(AppEvent::PointerDown {
            pos: Vec2::new(220.0, 16.0),
            target: None,
            button: PointerButton::Left,
            click_count: 1,
        });
        rt.dispatch(click_event(NODE_TOGGLE_THEME));
        assert_eq!(rt.app().completed_steps(), 4);

        let cmds = rt.drain_window_commands();
        assert!(cmds.contains(&WindowCommand::ToggleMaximize));
        assert!(cmds.contains(&WindowCommand::StartDrag));
    }
}
