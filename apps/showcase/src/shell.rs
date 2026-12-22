//! 自举（dogfooded）的应用外壳。
//!
//! `GalleryApp` 拥有导航、环境开关与演示状态。它绘制自定义标题栏、
//! 可折叠的 NavigationView、页面视口与 `ExampleCard` 组合，使 showcase
//! 演练真实应用会使用的同一套图元。
//!

use accesskit::Role;
use unbound_anim::{CubicBezier, MotionPolicy};
use unbound_app::{
    ContentPageSpec, ContentTransitionHostDesc, ContentTransitionHostState, MountPolicy,
    PageTransitionTransform, WidgetStateStore,
};
use unbound_backdrop::{BackdropCombination, BackdropPlan, BackdropSource, MaterialKind};
use unbound_headless::{Frame, FrameBuilder, NodeKind};
use unbound_icons::FluentIcon;
use unbound_input::{CursorKind, PointerButton};
use unbound_layout::LayoutStats;
use unbound_math::{Rect, Vec2};
use unbound_platform::{Modifiers, PlatformKey};
use unbound_text::{SearchConfig, TextStyle};
use unbound_theme::{ThemePreference, Token};
use unbound_widgets::curve_editor::{CurveEditorDesc, CurveEditorState, CurveHandle};
use unbound_widgets::diff::{SceneDiff, diff_primitives};
use unbound_widgets::navigation_view::{
    NAVIGATION_VIEW_COMPACT_PANE_LENGTH, NavigationViewBackButtonVisible, NavigationViewDesc,
    NavigationViewEvent, NavigationViewItem, NavigationViewLayout, NavigationViewMenuItem,
    NavigationViewPaneDisplayMode, NavigationViewRowKind, NavigationViewState,
    NavigationViewTitleBarSync, emit_navigation_view, navigation_view_row_node,
};
use unbound_widgets::overlay::Placement;
use unbound_widgets::primitive::{glyphs as emit_glyphs, surface};
use unbound_widgets::rich_text_line::{ColoredGlyphQuad, SpanDecoration};
use unbound_widgets::scroll::{ScrollbarAxis, scrollbar_thumb_node, scrollbar_track_node};
use unbound_widgets::{
    CompletionMode, ControlState, OverlaySurface, ResolvedSearchItem, SEARCH_BOX_POPUP_PADDING,
    SearchBoxDesc, SearchBoxEscapeStage, SearchBoxEvent, SearchBoxKey, SearchBoxMode,
    SearchBoxVisual, SearchItem, SearchItemKind, ThemeModeToggleDesc, WidgetCatalogId,
    WidgetOutput, WindowCaptionButtonControlStates, WindowCaptionButtons,
    WindowCaptionButtonsLayout, WindowCaptionFrameHitContract, build_search_row_rich_text,
    emit_search_box_with_shaper, emit_theme_mode_toggle, emit_window_caption_buttons,
    reduce_search_box, search_box_clear_node, search_box_scroll_node,
};

use crate::canvas::{AlignX, AlignY, Canvas, RangeZone};
use crate::gallery::{self, Labels, Palette};
use crate::layout_tree::{CardLayout, KnobRow, PageLayout, ShellLayout, ShellTree};
use unbound_widgets::{ControlCategory, ControlClass, ControlOrigin, ControlRoadmap};

use crate::pages::{self, CategoryId, DemoCtx, KnobSpec, PageId, PageTemplate};
use crate::state::{EditorId, GalleryState, ZOOM_STEPS};
use crate::target::{self, ROOT, Target};
use crate::widgets::{self, Icon};

/// `NavigationView` 展开窗格宽度（与展厅壳层既有设计一致）。
const NAV_OPEN_PANE_LENGTH: f32 = 248.0;
/// 侧边栏顶部独立视图切换器（`Category | Origin` 分段切换条 + 轻量 `Planned` 开关）预留槽位高度。
const NAV_SWITCHER_SLOT_HEIGHT: f32 = 38.0;
/// 侧边栏视图切换器可见所需的最小展开宽度阈值（折叠为 48px 图标轨时自动隐藏）。
const NAV_SWITCHER_MIN_PANE_WIDTH: f32 = 180.0;
/// `NavigationView` 控件的稳定节点标识（高位标签避开 `target.rs` 的 1..=26）。
pub const NAV_VIEW_NODE: u64 = 94u64 << 56;
/// `NavigationView` 垂直滚动条滑块子命中节点标识。
pub const NAV_SCROLLBAR_THUMB_NODE: u64 =
    scrollbar_thumb_node(NAV_VIEW_NODE, ScrollbarAxis::Vertical);
/// `NavigationView` 垂直滚动条轨道子命中节点标识。
pub const NAV_SCROLLBAR_TRACK_NODE: u64 =
    scrollbar_track_node(NAV_VIEW_NODE, ScrollbarAxis::Vertical);

/// showcase 左侧边栏导航菜单的统一 `ScrollableArea` 键（与 `NavigationView` 滚轮链和中键自动滚动对齐）。
pub const NAV_SCROLL_AREA_ID: u64 = 0x5348_4F57_4E41_5600;
/// showcase 主内容视口的统一 `ScrollableArea` 键（与 `Target::ContentScrollbar` 同源）。
pub const CONTENT_SCROLL_AREA_ID: u64 = 0x5348_4F57_434F_4E54;
/// showcase 演示虚拟列表卡片 0/1 的统一 `ScrollableArea` 键。
pub const LIST_SCROLL_AREA_IDS: [u64; 2] = [0x5348_4F57_4C53_5430, 0x5348_4F57_4C53_5431];
/// showcase 像素对照检视台列表的统一 `ScrollableArea` 键。
pub const PARITY_LIST_SCROLL_AREA_ID: u64 = 0x5348_4F57_5041_5249;
/// 顶栏与页脚悬停工具提示的稳定节点标识（高位标签避开 `target.rs` 与 `NAV_VIEW_NODE`）。
const TOP_BAR_TOOLTIP_NODE: u64 = 95u64 << 56;
/// 编辑器上下文菜单容器的临时节点标识（子热区会重映射回 `Target::EditorMenuItem`）。
const EDITOR_MENU_NODE: u64 = 96u64 << 56;
/// 搜索下拉面板底部「清空历史」按钮的稳定节点标识。
const SEARCH_CLEAR_HISTORY_NODE: u64 = 97u64 << 56;
/// 展台标题栏与顶部工具栏地标焦点作用域标识（`F6` / `Shift+F6` 第 1 地标）。
pub const SHOWCASE_TOP_BAR_LANDMARK_SCOPE: u64 = 98u64 << 56;
/// 展台主内容区地标焦点作用域标识（`F6` / `Shift+F6` 第 3 地标）。
pub const SHOWCASE_CONTENT_LANDMARK_SCOPE: u64 = 99u64 << 56;
/// 搜索下拉面板底部状态与快捷键提示栏高度（逻辑像素）。
const SEARCH_OVERLAY_FOOTER_HEIGHT: f32 = 28.0;

fn decode_search_row_node(node: u64) -> Option<usize> {
    let base = target::id(Target::Search).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let low = node ^ base;
    if (0x5342_1000..0x5342_2000).contains(&low) {
        Some((low - 0x5342_1000) as usize)
    } else {
        None
    }
}

fn decode_search_history_delete_node(node: u64) -> Option<usize> {
    let base = target::id(Target::Search).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let low = node ^ base;
    if (0x5342_2000..0x5342_3000).contains(&low) {
        Some((low - 0x5342_2000) as usize)
    } else {
        None
    }
}

fn is_search_sub_node(node: u64) -> bool {
    let search_node = target::id(Target::Search);
    node == search_node
        || node == search_box_clear_node(search_node)
        || node == search_box_scroll_node(search_node)
        || node == SEARCH_CLEAR_HISTORY_NODE
        || decode_search_row_node(node).is_some()
        || decode_search_history_delete_node(node).is_some()
}

/// 过滤出数字字符，最多三位。
fn numeric_only(text: &str) -> String {
    text.chars()
        .filter(|character| character.is_ascii_digit())
        .take(3)
        .collect()
}

/// 标题栏语言下拉菜单的面板最小宽度（绘制与无障碍语义节点共用）。
const LANG_MENU_WIDTH: f32 = 148.0;

/// 标题栏窗口缩放下拉菜单的面板最小宽度（绘制与无障碍语义节点共用）。
const ZOOM_MENU_WIDTH: f32 = 132.0;

/// 编译期完备性门禁：验证侧边栏（主分类 + 固定页脚）100% 且零重复覆盖全部 `PageId::ALL`、
/// 全部 `WidgetCatalogId::ALL` 以及 `PageId::Systems` 覆盖全部引擎子系统。
const _: () = {
    let mut page_idx = 0;
    while page_idx < PageId::ALL.len() {
        let candidate = PageId::ALL[page_idx];
        let mut count = if matches!(
            candidate,
            PageId::Home | PageId::Telemetry | PageId::Settings
        ) {
            1
        } else {
            0
        };
        let mut cat_idx = 0;
        while cat_idx < CategoryId::ALL.len() {
            let pages = CategoryId::ALL[cat_idx].pages();
            let mut p = 0;
            while p < pages.len() {
                if pages[p] as u8 == candidate as u8 {
                    count += 1;
                }
                p += 1;
            }
            cat_idx += 1;
        }
        assert!(
            count == 1,
            "PageId missing or duplicated in showcase sidebar or footer"
        );
        page_idx += 1;
    }
    assert!(
        pages::SIDEBAR_COMPONENT_IDS.len() == unbound_widgets::WidgetCatalogId::COUNT,
        "SIDEBAR_COMPONENT_IDS count must equal WidgetCatalogId::COUNT"
    );
    assert!(
        pages::SubsystemId::ALL.len() == pages::SubsystemId::COUNT,
        "SubsystemId::ALL count mismatch"
    );
};

/// 返回导航视图挂载的全部导航目标（含首页、全部控件、10 大功能分类、全部目录控件、2 个默认折叠专题分组、实验室页与页脚独占项）。
#[must_use]
pub fn sidebar_all_targets() -> Vec<Target> {
    let mut targets = Vec::with_capacity(
        2 + ControlCategory::COUNT + PageId::ALL.len() + pages::SIDEBAR_COMPONENT_IDS.len() + 4,
    );
    targets.push(Target::NavPage(PageId::Home.index() as u8));
    targets.push(Target::NavPage(PageId::Components.index() as u8));
    for cat in ControlCategory::ALL {
        targets.push(Target::NavCategory(cat.index() as u8));
        for comp_id in cat.controls() {
            targets.push(Target::NavComponent(comp_id as u8));
        }
    }
    targets.push(Target::NavLabGroup(0));
    for page in CategoryId::Design.pages() {
        targets.push(Target::NavPage(page.index() as u8));
    }
    targets.push(Target::NavLabGroup(1));
    for category in CategoryId::ALL {
        if matches!(category, CategoryId::Components | CategoryId::Design) {
            continue;
        }
        for page in category.pages() {
            targets.push(Target::NavPage(page.index() as u8));
        }
    }
    targets.push(Target::Footer(0));
    targets.push(Target::Footer(1));
    targets
}

/// 自定义标题栏请求的窗口动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WindowCommand {
    /// 最小化窗口。
    Minimize,
    /// 切换最大化状态。
    ToggleMaximize,
    /// 关闭窗口。
    Close,
}

/// 页面垂直滚动条的几何信息。
///
/// 滑块是真实控件：可拖拽，且点击轨道可跳转。仅作为绘制矩形存在的滚动条只是装饰，
/// 而非控件。
///
#[derive(Copy, Clone, Debug)]
struct Scrollbar {
    track: Rect,
    thumb_h: f32,
    max_scroll: f32,
}

impl Scrollbar {
    /// 指定滚动位置对应的滑块顶部边缘。
    fn thumb_top(&self, scroll: f32) -> f32 {
        let t = (scroll / self.max_scroll).clamp(0.0, 1.0);
        self.track.origin.y + (self.track.size.y - self.thumb_h) * t
    }

    /// 滑块顶部边缘对应的滚动位置。
    fn scroll_for(&self, thumb_top: f32) -> f32 {
        let span = (self.track.size.y - self.thumb_h).max(1.0);
        let t = ((thumb_top - self.track.origin.y) / span).clamp(0.0, 1.0);
        t * self.max_scroll
    }
}

/// 计算内容区外层最大纵向滚动距离；锁屏检视台模板与模块化设置页禁用外层滚动。
fn content_max_scroll(layout: &ShellLayout, page: &PageLayout) -> f32 {
    if page.template == PageTemplate::Inspector
        || matches!(
            page.page,
            PageId::Settings | PageId::PathPicker | PageId::DagTable
        )
    {
        return 0.0;
    }
    (page.content_height - layout.content.size.y + 48.0).max(0.0)
}

/// 页面滚动条；当页面无需滚动时为 `None`。
fn content_scrollbar(layout: &ShellLayout, page: &PageLayout) -> Option<Scrollbar> {
    let max_scroll = content_max_scroll(layout, page);
    if max_scroll <= 1.0 {
        return None;
    }
    // 轨道距右缘保留 8px，使 12px 命中热区（`[W-18, W-6]`）严格避开 Win32 外圈 6px `HTRIGHT` 缩放边框。
    let track = Rect::new(
        layout.content.max().x - 14.0,
        layout.content.origin.y + 8.0,
        6.0,
        (layout.content.size.y - 16.0).max(1.0),
    );
    let thumb_h = (track.size.y * layout.content.size.y / page.content_height.max(1.0))
        .clamp(28.0, track.size.y);
    Some(Scrollbar {
        track,
        thumb_h,
        max_scroll,
    })
}

/// 应用程序。
pub struct GalleryApp {
    pub state: GalleryState,
    /// 整窗云母背板（壁纸派生；默认启用，Win11 的层次依赖它）。
    pub mica: unbound_app::MicaBackdrop,
    pub scene: gallery::Gallery,
    /// 当前帧表面材质解析上下文（与运行时 `SceneCollector` 同步，ADR-0085）。
    pub(crate) surface_context: unbound_widgets::SurfaceContext,
    pub labels: Labels,
    pub layout: ShellLayout,
    /// 上次重建产生的焦点顺序。
    ///
    /// 运行时在 `view` 之后立即将其纳入 `FocusManager`，因此它是输出，
    /// 绝非第二套事实来源。
    pub focus_order: Vec<u64>,
    /// 上次重建产生的完整声明式焦点树指令（包含地标 `FocusScope`、侧边栏漫游作用域与叶节点）。
    pub focus_emits: Vec<unbound_widgets::FocusEmit>,
    /// 上次重建产生的命中区域。
    ///
    /// 运行时在 `view` 之后立即将其纳入 `Router`；外壳不再保留自己的路由器。
    ///
    pub regions: Vec<unbound_input::HitRegion>,
    pub ranges: Vec<RangeZone>,
    pub scroll_zones: Vec<(Rect, u8)>,
    pub semantics: unbound_a11y::Semantics,
    /// 上次重建产生的连续文本 Arena 快照（供 `view()` 回传至运行时右键复制反查）。
    pub text_arena: String,
    /// 上次重建产生的文本命中区间列表。
    pub text_spans: Vec<unbound_app::TextHitSpan>,
    /// 上次重建产生的裁剪 AABB 快照（与 `text_spans` 中 `clip_idx` 一一对应）。
    pub clip_aabbs: Vec<[f32; 4]>,
    /// 外壳几何信息所源自的布局树。
    ///
    /// 该树是外壳矩形的单一事实来源：标题栏、导航窗格与页面均由 `LayoutEngine` 求解，
    /// 而非在本文件中手算。
    ///
    tree: ShellTree,
    page_layout: Option<PageLayout>,
    /// 规范导航视图状态机（ADR-0026）：托管 Auto 三档响应、弹簧动效与独立滚动。
    pub nav_view: NavigationViewState,
    /// 最近一帧 `NavigationView` 求解出的几何布局。
    pub nav_layout: NavigationViewLayout,
    /// 进入 `PageId::Settings` 前外层 `NavigationView` 的展开状态快照（离页时恢复，ADR-0114 §6）。
    nav_pane_open_before_settings: Option<bool>,
    /// 进入 `PageId::Settings` 前的页面快照（无快照时回退 `PageId::Home`，ADR-0114 §6）。
    page_before_settings: Option<PageId>,
    /// 当前场景的上传代次。
    ///
    /// 每次重建且*仅*在重建时递增代次：当世代未推进时 GPU 跳过上传，
    /// 因此忘记递增的宿主会显示过期帧。将计数器绑定到重建本身使该错误不可能发生。
    ///
    ///
    generation: u64,
    /// 字形图集执行驱逐所依据的时钟。
    ///
    /// 图集丢弃最近最少*使用*的字形，“使用”按帧数度量。因此每次重建都必须推进时钟——
    /// 否则所有槽位看起来一样旧，图集将永远驱逐相同的字形。它刻意与上传代次分离：
    /// 代次仅在场景*形状*变化时推进，且在外部 diff 模式下由宿主持有。
    ///
    ///
    ///
    atlas_clock: u64,
    last_revision: u64,
    last_hover: Option<u64>,
    last_pressed: Option<u64>,
    last_focus: Option<u64>,
    last_focus_visible: bool,
    last_viewport: (f32, f32),
    pointer: Vec2,
    panning: Option<Vec2>,
    dragging_range: Option<u64>,
    effective_scale: f32,
    pending_window: Option<WindowCommand>,
    /// 待交由运行时执行的 UI DevTools 开关切换请求。
    pending_devtools_toggle: bool,
    /// 待交由运行时同步的主内容区滚动目标（用于跨页跳转至指定专题卡片）。
    pending_content_scroll: Option<f32>,
    /// 展厅自持的稀疏图标交互微动效托管控制器（ADR-0134）。
    pub icon_motions: unbound_app::IconMotionController,
    /// 图标动效虚拟时钟（秒）。
    icon_motion_clock_secs: f64,
    /// 图标动效帧纪元计数器（用于帧末 `gc_unseen`）。
    icon_motion_frame: u64,
    /// 为标题栏图标镜像原生窗口的最大化状态。
    pub window_maximized: bool,
    /// 当页面高于视口时显示的页面滚动条。
    scrollbar: Option<Scrollbar>,
    /// 拖拽过程中滑块内部的抓取偏移量。
    scroll_drag: Option<f32>,
    /// 虚拟列表滚动条拖拽状态：`(card, grab offset)`。
    list_scroll_drag: Option<(usize, f32)>,
    /// Parity 检视台左侧用例列表滚动条拖拽过程中的滑块抓取偏移量。
    parity_list_scroll_drag: Option<f32>,
    /// 组件详情页内可拖拽滚动条（`ScrollView` / `ScrollViewer` / `AnnotatedScrollBar`）的捕获态：
    /// `(组件 ID, 卡片索引, 指针距滑块顶部抓取偏移)`。
    sandbox_scroll_drag: Option<(WidgetCatalogId, usize, f32)>,
    /// 上次从运行时 `NAV_SCROLL_AREA_ID` 同步的侧边栏滚动偏移（避免覆写直接调用 `GalleryApp::wheel` 的变更）。
    pub(crate) last_rt_nav_scroll: f32,
    /// 上次重建中发生变化的图元范围。
    ///
    /// 空列表表示“整个场景已变化”，渲染器需全量上传；非空列表表示“仅这些切片变化”，
    /// 这正是将悬停交互转为寥寥数个字节上传的关键。
    ///
    dirty_ranges: Vec<(u32, u32)>,
    /// 布局所依赖的输入。
    ///
    /// 悬停、按压或焦点变化不会移动任何元素，因此不会为其重新求解布局：
    /// 该帧的布局开销保持为零。
    layout_key: LayoutKey,
    /// 宿主运行时是否拥有帧 diff。
    ///
    /// showcase 由 `unbound_app::AppRuntime` 驱动，后者每帧对图元列表做一次 diff。
    /// 此处再做一次 diff 会为同一结果扫描整个场景两次。
    ///
    external_diff: bool,
    /// 当前帧的布局统计信息。
    frame_layout_stats: LayoutStats,
    /// 每个控件拥有的图元范围。
    ///
    /// 这些范围将脏切片归因回拥有它的控件：悬停修补必须停留在单个控件的跨度内。
    ///
    node_spans: rustc_hash::FxHashMap<u64, (u32, u32)>,
    /// 本帧实际运行的真实控件发射器，用于覆盖率门禁。
    emitted_widgets: rustc_hash::FxHashSet<unbound_widgets::WidgetCatalogId>,
    /// 主壳层真实自更新闭环控制器（严格独立于 `Components` 页更新沙箱）。
    pub updater: crate::updater::ShowcaseUpdater,
    /// 主壳层更新状态徽标下载环动画相位（`0.0..1.0`）。
    pub(crate) updater_badge_phase: f32,
    /// 主壳层真实安装产物运行时桥接器（严格独立于 `Components` 页安装产物沙箱）。
    pub install_artifacts: unbound_installer_bridge::InstallArtifactsSettingsBridge,
    /// 已同步至 `SettingsViewState` 的最近安装产物运行时版本号。
    pub(crate) install_artifacts_revision: u64,
    /// 安装产物切页防抖刷新单调时钟起点。
    pub(crate) install_artifacts_clock: std::time::Instant,
    /// 是否由 CLI `--install-artifacts-preview` 锁定模拟预览态（防止启动探针覆写预置草稿）。
    pub(crate) install_artifacts_preview_locked: bool,
    /// 是否已执行过一次 `TextRenderPageState::try_restore()` 惰性恢复。
    text_render_restored: bool,
    /// 由点击、导航或无障碍动作引发的焦点请求。
    ///
    /// 运行时拥有焦点管理器，因此外壳仅记录请求并在归约后交出。
    ///
    pending_focus: Option<u64>,
    /// 由无障碍动作引发的失焦请求。
    pending_blur: bool,
    /// 编辑器上下文菜单。
    menu: unbound_widgets::context_menu::ContextMenuState,
    /// 打开菜单的编辑器。
    menu_owner: Option<EditorId>,
    /// 打开 `PanelStack` 标题栏右键菜单的目标面板 ID。
    panel_stack_menu_target: Option<String>,
    /// 右键菜单页脚快捷键悬停弹窗状态（零闪烁展开 + 6dp 桥接走廊 + 120ms 宽限期）。
    editor_menu_hover_popover: unbound_widgets::NestedHoverPopoverState,
    /// 当前是否按住 `Alt` 修饰键（供 `PanelStack` 的 `Alt + Left Click` 独奏/反转使用）。
    alt_held: bool,
    /// 等待宿主执行的剪贴板动作。
    pending_clipboard: Option<ClipboardRequest>,
    /// 正在拖拽选择文本的编辑器及其命中节点。
    drag_editor: Option<(EditorId, u64)>,
    /// 打开菜单时剪贴板是否含有可粘贴文本。
    clipboard_has_text: bool,
    /// 顶栏工具按钮与页脚入口的悬停 Tooltip 延迟状态机。
    tooltip: unbound_widgets::tooltip::TooltipState,
    /// 已向运行时 `TimerQueue` 注册的 Tooltip 一次性延迟定时器令牌（ADR-0035）。
    tooltip_timer: Option<unbound_app::TimerToken>,
    /// 当前已调度定时器对应的悬停目标节点键。
    tooltip_timer_anchor: Option<u64>,
    /// 按语言缓存的全局 `SearchBox` 候选项列表（避免每帧重复拼接全量关键词）。
    search_items_cache: Option<(unbound_app::Locale, Vec<SearchItem>)>,
    /// 最近一帧 `emit_search_box` 声明的下拉滚动区（交由 `scroll_areas()` 统一注册）。
    search_scroll_area: Option<unbound_widgets::ScrollableArea>,
    /// 最近一帧搜索下拉浮层的实际屏幕边界（供滚轮拦截与无头检查复用）。
    search_overlay_bounds: Option<Rect>,
    /// 零锁托盘急救回调累计触发计数器（供后台托盘线程直接原子递增）。
    pub(crate) tray_rescue_counter: std::sync::Arc<std::sync::atomic::AtomicU32>,
    /// 零锁托盘急救回调「恢复心跳」信号标志。
    pub(crate) tray_rescue_resume: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// 零锁托盘急救回调「强制退出」武装开关（仅真实桌面窗口模式启用，无头测试保持关闭）。
    pub(crate) tray_rescue_force_exit: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// 进程内多窗口独立演示共享协调中心（由多窗口宿主注入，无头单窗模式下为 `None`）。
    demo_hub: Option<std::sync::Arc<crate::standalone_demo::DemoSessionHub>>,
    /// 待由 `GalleryApp::reduce` 转为 `WindowCommand::OpenWindow` 的独立演示窗口队列。
    pending_standalone_launches: Vec<crate::standalone_demo::StandaloneDemoKind>,
    /// 最近一帧 Shift 修饰键按住状态（用于 3D 视口 `Shift + Left` 平移手势）。
    pub(crate) shift_held: bool,
    /// 顶层导航方向自适应内容切换宿主状态机（双轨转场与 `MountPolicy` 保活）。
    pub content_host: ContentTransitionHostState,
    /// 顶层导航内容切换宿主绑定的作用域级控件状态池（`ScopedFreeze`）。
    content_scope_store: WidgetStateStore,
    /// 顶层导航与内容切页统一消费的全局 [`MotionPolicy`]。
    content_motion_policy: MotionPolicy,
}

/// 等待宿主执行的剪贴板动作。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardRequest {
    /// 将文本写入剪贴板。
    Write(String),
    /// 读取剪贴板并粘贴。
    Read,
}

/// 运行时为本帧解析出的交互状态。
///
/// 外壳不再自行路由指针：运行时的 `Router` 挑选悬停 / 按压节点，
/// 其 `FocusManager` 拥有聚焦节点。因此绘制一帧只需只读快照，而非第二个路由器。
///
///
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// 指针下方的节点。
    pub hovered: Option<u64>,
    /// 指针正在按压的节点。
    pub pressed: Option<u64>,
    /// 当前聚焦的节点。
    pub focused: Option<u64>,
    /// 是否应显示键盘焦点视觉框。
    pub focus_visible: bool,
}

/// 外壳布局所依赖的输入。
///
/// 键相同的两帧具有相同的几何信息，因此第二帧无需再次求解。
///
#[derive(Copy, Clone, PartialEq, Eq)]
struct LayoutKey {
    width: u32,
    height: u32,
    nav_width: u32,
    page: u8,
    locale: u8,
    /// 当前激活的单控件详情 ID；`u16::MAX` 表示非单控件详情页。
    active_component: u16,
    /// 当前激活的分类索引 ID；`u8::MAX` 表示 All Controls 或非分类页。
    active_category: u8,
    /// 侧边栏导航视图模式（0 = 按功能分类，1 = 按组件来历）。
    nav_tree_mode: u8,
    /// 当前激活的组件来历索引；`u8::MAX` 表示未按来历过滤。
    active_origin: u8,
    /// 当前来源筛选标识。
    origin_filter: u8,
    /// 当前具体出处项目筛选标识。
    specific_origin_filter: u8,
    /// 是否包含规划中条目。
    include_planned: bool,
    /// 当前激活的规划条目索引；`u16::MAX` 表示未查看规划详情。
    active_roadmap: u16,
    /// 首页快捷区标签索引。
    home_quick_tab: u8,
    /// 处于打开状态的代码面板（支持最多 192 张卡片）。
    code_mask: [u64; 3],
    /// 已载入的像素对照用例数；`u32::MAX` 表示报告尚未载入。
    parity_cases: u32,
}

impl Default for GalleryApp {
    fn default() -> Self {
        Self::new()
    }
}

impl GalleryApp {
    /// 在首页创建展厅。
    #[must_use]
    pub fn new() -> Self {
        let labels = Labels::new();
        let mut state = GalleryState::default();
        state.text_render.report = labels.cache.report();
        let mut updater = crate::updater::ShowcaseUpdater::new_default();
        let _ = updater.sync_to_settings(state.settings_controller.view_state_mut());
        let install_artifacts =
            unbound_installer_bridge::InstallArtifactsSettingsBridge::from_config(
                unbound_installer_bridge::InstallArtifactsConfig::new(),
            );
        let install_artifacts_revision = install_artifacts.revision();
        // 保留默认桌面视口用于初始化 NavigationView 展开态，但跳过构造期冗余 1280×800 Taffy 预布局；
        // 首帧按真实窗口视口执行一次 Taffy 求值即可。
        let init_viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);
        let init_nav_desc = build_navigation_view_desc(&state, init_viewport, None, true);
        let nav_view = NavigationViewState::from_desc(&init_nav_desc);
        let init_page_scope = Self::page_scope_id(state.active_page);
        let mut content_host =
            ContentTransitionHostState::new(init_page_scope, MountPolicy::lazy_keep_alive(Some(8)));
        let mut content_scope_store = WidgetStateStore::new();
        let init_host_desc = build_shell_content_host_desc(&state, init_nav_desc.pane_display_mode);
        let _ = content_host.sync(
            &init_host_desc,
            MotionPolicy::normal(),
            &mut content_scope_store,
        );
        // 10 个控件分类默认折叠，首屏导航树保持简洁直观（ADR 0036）。
        // 跳过构造期冗余 `compute_layout`，首帧 `rebuild_inner` 会按真实视口完整求解并回写。
        let nav_layout = NavigationViewLayout::default();
        let tree = ShellTree::new();
        let layout = ShellLayout {
            viewport: Rect::ZERO,
            top_bar: Rect::ZERO,
            nav: Rect::ZERO,
            content: Rect::ZERO,
            nav_width: 0.0,
            nav_toggle: Rect::ZERO,
            search: Rect::ZERO,
            lang: Rect::ZERO,
            theme: Rect::ZERO,
            zoom: Rect::ZERO,
            snap: Rect::ZERO,
            hud: Rect::ZERO,
            devtools: Rect::ZERO,
            window_minimize: Rect::ZERO,
            window_maximize: Rect::ZERO,
            window_close: Rect::ZERO,
            compact: false,
            wide: false,
        };
        Self {
            state,
            mica: unbound_app::MicaBackdrop::new(),
            scene: gallery::Gallery::new(),
            surface_context: unbound_widgets::SurfaceContext::default(),
            labels,
            layout,
            focus_order: Vec::new(),
            focus_emits: Vec::new(),
            regions: Vec::new(),
            ranges: Vec::new(),
            scroll_zones: Vec::new(),
            semantics: unbound_a11y::Semantics::new(ROOT),
            text_arena: String::new(),
            text_spans: Vec::new(),
            clip_aabbs: Vec::new(),
            tree,
            page_layout: None,
            nav_view,
            nav_layout,
            nav_pane_open_before_settings: None,
            page_before_settings: None,
            generation: 0,
            atlas_clock: 0,
            last_revision: 0,
            last_hover: None,
            last_pressed: None,
            last_focus: None,
            last_focus_visible: false,
            last_viewport: (0.0, 0.0),
            pointer: Vec2::ZERO,
            panning: None,
            dragging_range: None,
            effective_scale: 1.0,
            pending_window: None,
            pending_devtools_toggle: false,
            pending_content_scroll: None,
            icon_motions: unbound_app::IconMotionController::new(),
            icon_motion_clock_secs: 0.0,
            icon_motion_frame: 0,
            window_maximized: false,
            scrollbar: None,
            scroll_drag: None,
            list_scroll_drag: None,
            parity_list_scroll_drag: None,
            sandbox_scroll_drag: None,
            last_rt_nav_scroll: 0.0,
            dirty_ranges: Vec::new(),
            layout_key: LayoutKey {
                width: 0,
                height: 0,
                nav_width: 0,
                page: u8::MAX,
                locale: u8::MAX,
                active_component: u16::MAX,
                active_category: u8::MAX,
                nav_tree_mode: 0,
                active_origin: u8::MAX,
                origin_filter: 0,
                specific_origin_filter: 0,
                include_planned: true,
                active_roadmap: u16::MAX,
                home_quick_tab: 0,
                code_mask: [0; 3],
                parity_cases: u32::MAX,
            },
            external_diff: false,
            frame_layout_stats: LayoutStats::default(),
            node_spans: rustc_hash::FxHashMap::default(),
            emitted_widgets: rustc_hash::FxHashSet::default(),
            updater,
            updater_badge_phase: 0.0,
            install_artifacts,
            install_artifacts_revision,
            install_artifacts_clock: std::time::Instant::now(),
            install_artifacts_preview_locked: false,
            text_render_restored: false,
            pending_focus: None,
            pending_blur: false,
            menu: unbound_widgets::context_menu::ContextMenuState::default(),
            menu_owner: None,
            panel_stack_menu_target: None,
            editor_menu_hover_popover: unbound_widgets::NestedHoverPopoverState::new(),
            alt_held: false,
            pending_clipboard: None,
            drag_editor: None,
            clipboard_has_text: false,
            tooltip: unbound_widgets::tooltip::TooltipState::new()
                .with_warmup_ms(unbound_widgets::tooltip::TOOLTIP_WARMUP_MS),
            tooltip_timer: None,
            tooltip_timer_anchor: None,
            search_items_cache: None,
            search_scroll_area: None,
            search_overlay_bounds: None,
            tray_rescue_counter: std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)),
            tray_rescue_resume: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            tray_rescue_force_exit: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            demo_hub: None,
            pending_standalone_launches: Vec::new(),
            shift_held: false,
            content_host,
            content_scope_store,
            content_motion_policy: MotionPolicy::normal(),
        }
    }

    /// 将顶层页面映射为稳定的内容切换宿主作用域 ID。
    #[must_use]
    const fn page_scope_id(page: PageId) -> u64 {
        page.index() as u64 + 1
    }

    /// 返回外壳当前生效的全局 [`MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.content_motion_policy
    }

    /// 更新外壳顶层导航与内容切换宿主消费的全局 [`MotionPolicy`]（减弱动效立即瞬切）。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.content_motion_policy = policy;
        self.state
            .list_transitions
            .borrow_mut()
            .set_motion_policy(policy);
        let nav_desc = build_navigation_view_desc(
            &self.state,
            self.layout.viewport,
            None,
            self.nav_view.is_pane_open,
        );
        self.nav_view
            .set_motion_policy(self.content_motion_policy, &nav_desc);
        self.sync_shell_content_host(nav_desc.pane_display_mode, false);
    }

    /// 同步顶层导航内容切换宿主的方向推导、双轨转场与 `ScopedFreeze` 作用域保活状态。
    fn sync_shell_content_host(
        &mut self,
        pane_mode: NavigationViewPaneDisplayMode,
        prime_step: bool,
    ) {
        let prev_scope = self.content_host.active_page_id();
        let host_desc = build_shell_content_host_desc(&self.state, pane_mode);
        self.content_scope_store.begin_frame();
        let sync_res = self.content_host.sync(
            &host_desc,
            self.content_motion_policy,
            &mut self.content_scope_store,
        );
        let active_scope = Self::page_scope_id(self.state.active_page);
        self.content_scope_store.enter_scope(active_scope);
        let saved_scroll = self.content_scope_store.use_state::<f32>(active_scope);
        *saved_scroll = self.state.content_scroll;
        self.content_scope_store.exit_scope(active_scope);
        let _ = self.content_scope_store.end_frame();
        if prime_step
            && prev_scope.is_some()
            && prev_scope != Some(active_scope)
            && !self
                .content_motion_policy
                .should_snap_for(unbound_app::MotionCategory::Movement, false)
            && sync_res.needs_animation
        {
            // 切页当帧推进一小步，确保首帧即呈现平滑位移与淡入而非全透明。
            let _ = self
                .content_host
                .tick(1.0 / 60.0, self.content_motion_policy);
        }
    }

    /// 注入进程内多窗口独立演示共享协调中心。
    pub fn set_demo_hub(&mut self, hub: std::sync::Arc<crate::standalone_demo::DemoSessionHub>) {
        self.demo_hub = Some(hub);
    }

    /// 读取已注入的进程内多窗口独立演示共享协调中心。
    #[must_use]
    pub fn demo_hub(&self) -> Option<&std::sync::Arc<crate::standalone_demo::DemoSessionHub>> {
        self.demo_hub.as_ref()
    }

    /// 请求以独立多窗口形式打开指定旗舰演示（入队 [`DemoSessionHub`] 并在 `reduce` 中发射 `OpenWindow`）。
    pub fn request_standalone_demo(&mut self, kind: crate::standalone_demo::StandaloneDemoKind) {
        if let Some(hub) = &self.demo_hub {
            let req = crate::standalone_demo::StandaloneDemoRequest::new(
                kind,
                self.state.locale,
                crate::theme::is_dark(self.state.theme),
            );
            hub.enqueue_launch(req);
        }
        self.pending_standalone_launches.push(kind);
        self.state.bump();
    }

    /// 排空待发射 `WindowCommand::OpenWindow` 的独立演示窗口队列。
    pub fn take_pending_standalone_launches(
        &mut self,
    ) -> Vec<crate::standalone_demo::StandaloneDemoKind> {
        core::mem::take(&mut self.pending_standalone_launches)
    }

    /// 武装或解除托盘急救菜单「强制退出」回调的真实进程退出行为。
    pub fn arm_tray_rescue_force_exit(&self, armed: bool) {
        self.tray_rescue_force_exit
            .store(armed, std::sync::atomic::Ordering::Release);
    }

    /// 读取零锁托盘急救回调的实时原子触发次数。
    #[must_use]
    pub fn tray_rescue_atomic_count(&self) -> u32 {
        self.tray_rescue_counter
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// 当前单调时间戳（毫秒），供 `SearchBox` 400ms 轻闭防重开守卫使用。
    #[must_use]
    fn clock_ms(&self) -> u64 {
        (self.state.demo.elapsed.max(0.0) * 1000.0) as u64
    }

    /// 构建当前语言与顶栏几何下的规范 [`SearchBoxDesc`]。
    pub fn search_box_desc(&mut self) -> SearchBoxDesc {
        let locale = self.state.locale;
        let prefix = self.state.t("search.component_prefix").to_owned();
        let needs_rebuild = self
            .search_items_cache
            .as_ref()
            .is_none_or(|(cached_locale, _)| *cached_locale != locale);
        if needs_rebuild {
            let items = crate::state::build_showcase_search_items(locale, &prefix);
            self.search_items_cache = Some((locale, items));
        }
        let items = self
            .search_items_cache
            .as_ref()
            .map(|(_, cached)| cached.clone())
            .unwrap_or_default();
        let search_rect = self.layout.search;
        let placeholder = if search_rect.size.x < 280.0 {
            self.state.t("top.search.short")
        } else {
            self.state.t("top.search.placeholder")
        };
        let shortcut_badge = if search_rect.size.x > 280.0 {
            Some("Ctrl+K".to_owned())
        } else {
            None
        };
        let mut desc = SearchBoxDesc::new(search_rect)
            .with_label(self.state.t("a11y.search"))
            .with_placeholder(placeholder)
            .with_shortcut_badge(shortcut_badge)
            .with_mode(SearchBoxMode::DropdownSuggest)
            .with_completion(CompletionMode::None)
            .with_search_config(SearchConfig::new())
            .with_collapse_below_width(Some(100.0))
            .with_items(items);
        desc.font_size = Self::editor_font_size(EditorId::Search);
        desc.min_popup_width = 380.0;
        desc.max_bytes = 256;
        desc
    }

    /// 激活由 `SearchBox` 提交的条目 ID 并记录 MRU 历史目标。
    fn activate_search_submission(&mut self, item_id: &str, query_before_submit: &str) {
        let Some(hit) = self.state.resolve_search_target(item_id) else {
            return;
        };
        if let Some(title) = match hit {
            crate::state::SearchHit::Page(page) => {
                Some(page.localized_info(self.state.locale).short.to_owned())
            }
            crate::state::SearchHit::Component(comp) => Some(
                crate::pages::components::component_nav_label_localized(comp, self.state.locale)
                    .to_owned(),
            ),
        } {
            let query_key = if query_before_submit.trim().is_empty() {
                title
            } else {
                query_before_submit.trim().to_owned()
            };
            self.state.record_search_history_target(&query_key, hit);
        }
        match hit {
            crate::state::SearchHit::Page(page) => self.navigate(page),
            crate::state::SearchHit::Component(component) => {
                self.navigate_to_component(component);
            }
        }
    }

    /// 取得指定编辑器是否持有焦点。
    fn editor_focused(&self, id: EditorId) -> bool {
        match id {
            EditorId::Search => self.state.search.focused,
            EditorId::Demo => self.state.demo.text.focused,
            EditorId::Fps => self.state.fps_input.focused,
        }
    }

    /// 取得指定编辑器底层 `TextEditState` 只读引用。
    fn editor_edit(&self, id: EditorId) -> &unbound_widgets::text_input::TextEditState {
        match id {
            EditorId::Search => &self.state.search.edit,
            EditorId::Demo => &self.state.demo.text.edit,
            EditorId::Fps => &self.state.fps_input.edit,
        }
    }

    /// 取得指定编辑器底层 `TextEditState` 可变引用。
    fn editor_edit_mut(&mut self, id: EditorId) -> &mut unbound_widgets::text_input::TextEditState {
        match id {
            EditorId::Search => &mut self.state.search.edit,
            EditorId::Demo => &mut self.state.demo.text.edit,
            EditorId::Fps => &mut self.state.fps_input.edit,
        }
    }

    /// 重置指定编辑器光标闪烁相位。
    fn editor_touch(&mut self, id: EditorId) {
        match id {
            EditorId::Search => self.state.search.touch(),
            EditorId::Demo => self.state.demo.text.touch(),
            EditorId::Fps => self.state.fps_input.touch(),
        }
    }

    /// 释放指定编辑器焦点。
    fn editor_blur(&mut self, id: EditorId) {
        match id {
            EditorId::Search => self.state.search.blur(),
            EditorId::Demo => self.state.demo.text.blur(),
            EditorId::Fps => self.state.fps_input.blur(),
        }
    }

    /// 编辑器使用的基础字号。
    const fn editor_font_size(id: EditorId) -> f32 {
        match id {
            EditorId::Search => 11.0,
            EditorId::Demo => 14.0,
            EditorId::Fps => 10.0,
        }
    }

    /// 让指定编辑器独占键盘焦点。
    fn focus_editor(&mut self, id: EditorId, node: u64) {
        for other in [EditorId::Search, EditorId::Demo, EditorId::Fps] {
            if other != id {
                self.editor_blur(other);
            }
        }
        match id {
            EditorId::Search => {
                let now_ms = self.clock_ms();
                let desc = self.search_box_desc();
                let _ = reduce_search_box(
                    &desc,
                    &mut self.state.search.inner,
                    &SearchBoxEvent::ClickTrigger { now_ms },
                );
                self.state.search.touch();
            }
            EditorId::Demo => self.state.demo.text.focus(),
            EditorId::Fps => self.state.fps_input.focus(),
        }
        self.pending_focus = Some(node);
        self.state.bump();
    }

    /// 当前持有焦点的编辑器。
    #[must_use]
    pub fn focused_editor(&self) -> Option<EditorId> {
        [EditorId::Search, EditorId::Demo, EditorId::Fps]
            .into_iter()
            .find(|id| self.editor_focused(*id))
    }

    /// 向指定编辑器归约一次编辑事件。
    pub fn editor_event(
        &mut self,
        id: EditorId,
        event: unbound_widgets::text_input::TextInputEvent,
    ) -> unbound_widgets::text_input::TextInputOutcome {
        use unbound_widgets::text_input::{TextInputDesc, TextInputEvent, reduce_text_input};

        // FPS 输入只接受数字，最多三位；粘贴与输入法提交同样过滤，
        // 避免非法字符经非按键通道进入缓冲区。
        let event = if id == EditorId::Fps {
            match event {
                TextInputEvent::Insert(text) => TextInputEvent::Insert(numeric_only(&text)),
                TextInputEvent::Paste(text) => TextInputEvent::Paste(numeric_only(&text)),
                TextInputEvent::ImeCommit { text } => TextInputEvent::ImeCommit {
                    text: numeric_only(&text),
                },
                TextInputEvent::ImePreedit { text, cursor } => {
                    let text = numeric_only(&text);
                    let cursor = cursor.map(|value| value.min(text.len()));
                    TextInputEvent::ImePreedit { text, cursor }
                }
                other => other,
            }
        } else {
            event
        };
        let outcome = if id == EditorId::Search {
            let desc = self.search_box_desc();
            let sb_outcome = reduce_search_box(
                &desc,
                &mut self.state.search.inner,
                &SearchBoxEvent::Text(event),
            );
            sb_outcome.text_outcome
        } else {
            let mut desc = TextInputDesc::new(Rect::new(0.0, 0.0, 1.0, 1.0));
            desc.font_size = Self::editor_font_size(id);
            desc.max_bytes = if id == EditorId::Fps { 3 } else { 256 };
            reduce_text_input(&desc, self.editor_edit_mut(id), &event)
        };
        if outcome.changed {
            self.editor_touch(id);
            self.sync_editor_scroll(id);
            self.state.bump();
        }
        if let Some(text) = outcome.copied.clone() {
            self.pending_clipboard = Some(ClipboardRequest::Write(text));
        }
        if let Some(text) = outcome.cut.clone() {
            self.pending_clipboard = Some(ClipboardRequest::Write(text));
        }
        if outcome.paste_requested {
            self.pending_clipboard = Some(ClipboardRequest::Read);
        }
        outcome
    }

    /// 保持插入符在编辑器可视范围内。
    fn sync_editor_scroll(&mut self, id: EditorId) {
        let font = Self::editor_font_size(id);
        let (text, cursor) = {
            let edit = self.editor_edit(id);
            (edit.text().to_owned(), edit.cursor())
        };
        let caret = crate::editor::caret_x(&mut self.labels, &text, cursor, font);
        let width = self.state.editor_view(id);
        self.editor_edit_mut(id).ensure_caret_visible(caret, width);
    }

    /// 取出待宿主执行的剪贴板动作。
    pub fn take_clipboard_request(&mut self) -> Option<ClipboardRequest> {
        self.pending_clipboard.take()
    }

    /// 将剪贴板文本粘贴到当前聚焦的编辑器。
    pub fn paste_text(&mut self, text: &str) {
        if let Some(id) = self.focused_editor() {
            self.editor_event(
                id,
                unbound_widgets::text_input::TextInputEvent::Paste(text.to_string()),
            );
            return;
        }
        if let Some(wid) = self.state.sandbox.active_text_widget {
            if wid == WidgetCatalogId::TagInput {
                let desc = unbound_widgets::tag_input::TagInputDesc::new(Rect::ZERO);
                if self
                    .state
                    .sandbox
                    .tag_input
                    .on_text_input(
                        &desc,
                        &unbound_widgets::text_input::TextInputEvent::Paste(text.to_string()),
                    )
                    .changed
                {
                    self.state.bump();
                }
                return;
            }
            let default = crate::state::ComponentSandboxState::default_text_for(wid);
            let mut desc =
                unbound_widgets::text_input::TextInputDesc::new(Rect::new(0.0, 0.0, 1.0, 1.0));
            desc.max_bytes = 4096;
            let edit = self.state.sandbox.text_edit_mut(wid, default);
            let outcome = unbound_widgets::text_input::reduce_text_input(
                &desc,
                edit,
                &unbound_widgets::text_input::TextInputEvent::Paste(text.to_string()),
            );
            if outcome.changed {
                self.state.bump();
            }
        }
    }

    /// 目标节点对应的编辑器。
    #[must_use]
    pub fn editor_for_target(target: Target) -> Option<EditorId> {
        match target {
            Target::Search => Some(EditorId::Search),
            Target::FpsInput => Some(EditorId::Fps),
            Target::Demo(page, _, 1)
                if page == PageId::TextField.index() as u8
                    || page == PageId::Fonts.index() as u8 =>
            {
                Some(EditorId::Demo)
            }
            _ => None,
        }
    }

    /// 命中区域中指定节点的边界。
    #[must_use]
    fn region_bounds(&self, node: u64) -> Option<Rect> {
        self.regions
            .iter()
            .find(|region| region.node == node)
            .map(|region| region.bounds)
    }

    /// 聚焦编辑器并把插入符放到指针位置。
    ///
    /// 本函数只负责定位插入符，绝不进入拖拽态：点击报告会在释放之后再次抵达这里，
    /// 若在此捕获拖拽，普通悬停就会被当作拖拽更新，形成幽灵选区。
    pub fn focus_editor_at(&mut self, id: EditorId, node: u64, position: Vec2, extend: bool) {
        self.focus_editor(id, node);
        let font = Self::editor_font_size(id);
        let padding = Self::editor_padding(id);
        let bounds = self.region_bounds(node).or(match id {
            EditorId::Search => Some(self.layout.search),
            _ => None,
        });
        let Some(bounds) = bounds else {
            return;
        };
        let local_x = position.x - bounds.origin.x - padding;
        let offset = {
            let edit = self.editor_edit(id).clone();
            crate::editor::pointer_offset(&mut self.labels, &edit, font, local_x)
        };
        let _ = self.editor_event(
            id,
            if extend {
                unbound_widgets::text_input::TextInputEvent::PointerDrag { offset }
            } else {
                unbound_widgets::text_input::TextInputEvent::PointerDown { offset }
            },
        );
        self.editor_touch(id);
    }

    /// 编辑器文本区域与控件边缘的内边距。
    const fn editor_padding(id: EditorId) -> f32 {
        match id {
            EditorId::Search => 36.0,
            EditorId::Demo => 18.0,
            EditorId::Fps => 6.0,
        }
    }

    /// 在编辑器上双击：选中指针下的单词。
    pub fn double_click_editor(&mut self, target: Target, position: Vec2) {
        let Some(id) = Self::editor_for_target(target) else {
            return;
        };
        let node = target::id(target);
        self.focus_editor(id, node);
        let bounds = self.region_bounds(node);
        let Some(bounds) = bounds else {
            return;
        };
        let local_x = position.x - bounds.origin.x - Self::editor_padding(id);
        let offset = {
            let edit = self.editor_edit(id).clone();
            crate::editor::pointer_offset(
                &mut self.labels,
                &edit,
                Self::editor_font_size(id),
                local_x,
            )
        };
        let _ = self.editor_event(
            id,
            unbound_widgets::text_input::TextInputEvent::DoubleClick { offset },
        );
    }

    /// 读取 Overlays 卡 2 可缩放弹窗当前选中的 `UiStateScope` 旋钮下标。
    fn resizable_popups_scope_idx(&self) -> usize {
        let card = pages::layout::RESIZABLE_POPUPS_CARD as usize;
        let spec = &pages::layout::OVERLAY_EXAMPLES[card].knobs[0];
        self.state.knob(PageId::Overlays, card, 0, spec) as usize
    }

    /// 在演示舞台上双击：当前用于可缩放弹窗边缘/角点热区的双击复位默认尺寸。
    pub fn double_click_demo(&mut self, target: Target) {
        let Target::Demo(page_idx, card, part) = target else {
            return;
        };
        let page = PageId::from_index(page_idx as usize);
        if page != PageId::Overlays || card != pages::layout::RESIZABLE_POPUPS_CARD {
            return;
        }
        let Some((is_modal, handle)) = pages::layout::decode_resizable_handle_part(part) else {
            return;
        };
        let scope_idx = self.resizable_popups_scope_idx();
        let (popup_key, spec, kind_label) = if is_modal {
            (
                pages::layout::RESIZABLE_MODAL_KEY,
                pages::layout::resizable_modal_spec(scope_idx),
                "StandardModal",
            )
        } else {
            (
                pages::layout::RESIZABLE_FLYOUT_KEY,
                pages::layout::resizable_flyout_spec(scope_idx),
                "Flyout",
            )
        };
        let rp = &mut self.state.demo.resizable_popups;
        if let Some(reset) = rp
            .session
            .double_click_reset(popup_key, &spec, &mut rp.store)
        {
            rp.reset_count = rp.reset_count.saturating_add(1);
            rp.last_feedback = format!(
                "Double-click {handle:?} reset {kind_label} to default{}",
                if reset.marked_persistent_dirty {
                    " (dirty)"
                } else {
                    ""
                }
            );
            self.state.bump();
        }
    }

    /// 在编辑器上三击：全选。
    pub fn triple_click_editor(&mut self, target: Target) {
        let Some(id) = Self::editor_for_target(target) else {
            return;
        };
        let node = target::id(target);
        self.focus_editor(id, node);
        let _ = self.editor_event(id, unbound_widgets::text_input::TextInputEvent::TripleClick);
    }

    /// 在编辑器上右键：按 WinUI 规则定位或保留选区，并在指针处打开上下文菜单。
    ///
    /// 绝不在菜单打开时主动做词选：点击位于选区之外时折叠选区并把插入符移到点击处；
    /// 位于选区内时保留选区；没有选区时只移动插入符。
    ///
    /// 更新当前 `Alt` 修饰键按住态（由运行时键盘事件同步）。
    pub fn set_alt_held(&mut self, held: bool) {
        self.alt_held = held;
    }

    pub fn open_editor_menu(&mut self, target: Target, position: Vec2, clipboard_has_text: bool) {
        if let Target::Demo(page, card, part) = target
            && page == PageId::DragDrop.index() as u8
            && card == pages::layout::PANEL_STACK_CARD
        {
            let ordered = self.state.demo.panel_stack.ordered_items();
            let panel_idx = if (pages::layout::PANEL_STACK_HEADER_BASE
                ..pages::layout::PANEL_STACK_HEADER_BASE + 10)
                .contains(&part)
            {
                Some((part - pages::layout::PANEL_STACK_HEADER_BASE) as usize)
            } else if (pages::layout::PANEL_STACK_TRAILING_ADD_BASE
                ..pages::layout::PANEL_STACK_TRAILING_ADD_BASE + 10)
                .contains(&part)
            {
                Some((part - pages::layout::PANEL_STACK_TRAILING_ADD_BASE) as usize)
            } else {
                None
            };
            if let Some(item) = panel_idx.and_then(|idx| ordered.get(idx)) {
                let node = target::id(target);
                self.menu_owner = None;
                self.panel_stack_menu_target = Some(item.id.clone());
                self.menu.open_at(position, node, Some(node));
                self.state.bump();
                return;
            }
        }
        let Some(id) = Self::editor_for_target(target) else {
            return;
        };
        self.panel_stack_menu_target = None;
        self.clipboard_has_text = clipboard_has_text;
        let node = target::id(target);
        self.focus_editor(id, node);
        let bounds = self.region_bounds(node);
        if let Some(bounds) = bounds {
            let local_x = position.x - bounds.origin.x - Self::editor_padding(id);
            let offset = {
                let edit = self.editor_edit(id).clone();
                crate::editor::pointer_offset(
                    &mut self.labels,
                    &edit,
                    Self::editor_font_size(id),
                    local_x,
                )
            };
            // 边界也视作选区内：点击恰好落在选区边缘时不应意外丢掉选区。
            let inside_selection = self
                .editor_edit(id)
                .selection()
                .is_some_and(|(start, end)| (start..=end).contains(&offset));
            if !inside_selection {
                let _ = self.editor_event(
                    id,
                    unbound_widgets::text_input::TextInputEvent::PointerDown { offset },
                );
            }
        }
        self.menu_owner = Some(id);
        self.menu.open_at(position, node, Some(node));
        self.state.bump();
    }

    /// 当前编辑器上下文菜单是否可见。
    #[must_use]
    pub fn editor_menu_open(&self) -> bool {
        self.menu.is_open()
    }

    /// 编辑器上下文菜单的描述符（已按视口定位）。
    #[must_use]
    fn editor_menu_desc(&self) -> Option<unbound_widgets::menu::MenuDesc> {
        use unbound_widgets::menu::{MenuDesc, MenuItem};

        if let Some(target_id) = self.panel_stack_menu_target.as_deref() {
            let demo = &self.state.demo.panel_stack;
            let labels =
                unbound_widgets::panel_stack::PanelStackLabels::for_locale(self.state.locale);
            let menu_ctx = demo.stack.menu_context(target_id, true, &demo.items);
            let host_items = vec![
                MenuItem::action("Add Layer Item")
                    .with_id(pages::layout::PANEL_STACK_HOST_ADD_LAYER),
                MenuItem::action("Inspect Panel").with_id(pages::layout::PANEL_STACK_HOST_INSPECT),
            ];
            let items = unbound_widgets::panel_stack::build_panel_stack_context_menu(
                &menu_ctx, &labels, host_items,
            );
            let footer = unbound_widgets::panel_stack::build_panel_stack_context_menu_footer(
                &menu_ctx, &labels,
            );
            let desc =
                MenuDesc::context_menu(Rect::new(0.0, 0.0, 232.0, 0.0), items).with_footer(footer);
            return Some(self.menu.desc_at(desc, self.layout.viewport));
        }

        let id = self.menu_owner?;
        let edit = self.editor_edit(id);
        let has_selection = edit.selection().is_some();
        let has_text = !edit.text().is_empty();
        let mut cut = MenuItem::action(self.state.t("menu.cut")).with_shortcut("Ctrl+X");
        let mut copy = MenuItem::action(self.state.t("menu.copy")).with_shortcut("Ctrl+C");
        let mut paste = MenuItem::action(self.state.t("menu.paste")).with_shortcut("Ctrl+V");
        let mut select_all =
            MenuItem::action(self.state.t("menu.select_all")).with_shortcut("Ctrl+A");
        if !has_selection {
            cut = cut.disabled();
            copy = copy.disabled();
        }
        if !self.clipboard_has_text {
            paste = paste.disabled();
        }
        if !has_text {
            select_all = select_all.disabled();
        }
        let desc = MenuDesc::new(
            Rect::new(0.0, 0.0, 184.0, 0.0),
            vec![cut, copy, paste, MenuItem::separator(), select_all],
        );
        Some(self.menu.desc_at(desc, self.layout.viewport))
    }

    /// 激活上下文菜单项。
    fn activate_editor_menu_item(&mut self, index: usize) {
        use unbound_widgets::text_input::TextInputEvent;
        if let Some(target_id) = self.panel_stack_menu_target.clone() {
            if let Some(desc) = self.editor_menu_desc()
                && let Some(item) = desc.items.get(index)
                && !item.disabled
            {
                let item_id = item.id.as_ref().map(|id| id.0.as_str()).unwrap_or_default();
                let keep_open = item.keep_open;
                if let Some(action) =
                    unbound_widgets::panel_stack::PanelStackMenuAction::from_menu_id(item_id)
                {
                    let items = self.state.demo.panel_stack.items.clone();
                    let _ = self
                        .state
                        .demo
                        .panel_stack
                        .stack
                        .apply_menu_action(action, &target_id, &items);
                    let excl = self.state.demo.panel_stack.stack.exclusive_mode;
                    self.state.set_knob(
                        PageId::DragDrop,
                        pages::layout::PANEL_STACK_CARD as usize,
                        2,
                        if excl { 1.0 } else { 0.0 },
                    );
                    self.state.demo.panel_stack.last_action = format!("Menu: {action:?}");
                } else if item_id == pages::layout::PANEL_STACK_HOST_ADD_LAYER {
                    self.state.demo.panel_stack.add_trailing_item("layers");
                } else if item_id == pages::layout::PANEL_STACK_HOST_INSPECT {
                    self.state.demo.panel_stack.last_action =
                        format!("Host action: Inspect '{target_id}'");
                }
                if !keep_open {
                    self.close_editor_menu(unbound_widgets::context_menu::ContextClose::Selection);
                } else {
                    self.state.bump();
                }
            }
            return;
        }
        let Some(id) = self.menu_owner else {
            return;
        };
        // 菜单项的可用性在这里再判一次：命中区域可能仍会收到点击，
        // 不能只依赖绘制阶段的置灰状态。
        let has_selection = self.editor_edit(id).selection().is_some();
        let has_text = !self.editor_edit(id).text().is_empty();
        let clipboard_has_text = self.clipboard_has_text;
        // 行索引包含分隔符：Cut=0、Copy=1、Paste=2、分隔符=3、Select all=4。
        match index {
            0 if has_selection => {
                let _ = self.editor_event(id, TextInputEvent::Cut);
            }
            1 if has_selection => {
                let _ = self.editor_event(id, TextInputEvent::Copy);
            }
            2 if clipboard_has_text => {
                self.pending_clipboard = Some(ClipboardRequest::Read);
            }
            4 if has_text => {
                let _ = self.editor_event(id, TextInputEvent::SelectAll);
            }
            _ => {}
        }
        self.close_editor_menu(unbound_widgets::context_menu::ContextClose::Selection);
    }

    /// 关闭编辑器上下文菜单。
    fn close_editor_menu(&mut self, reason: unbound_widgets::context_menu::ContextClose) {
        self.menu.close(reason);
        self.menu_owner = None;
        self.panel_stack_menu_target = None;
        self.editor_menu_hover_popover.close();
        self.state.bump();
    }

    /// 为标题栏图标镜像原生窗口的最大化状态。
    pub fn set_window_maximized(&mut self, maximized: bool) {
        self.window_maximized = maximized;
    }

    /// 设置每逻辑单位对应的物理像素数（`OS scale × app zoom`）。
    ///
    /// 此后绘制的所有内容按逻辑单位布局，但按此缩放比例光栅化字形并对齐矩形。
    ///
    pub fn set_effective_scale(&mut self, scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        self.effective_scale = scale.clamp(0.5, 4.0);
    }

    /// 当前使用的每逻辑单位物理像素数。
    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        self.effective_scale
    }

    /// 取出上次按压请求的窗口动作（如有）。
    pub fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.pending_window.take()
    }

    /// 取出并清空待处理的 UI DevTools 开关切换请求。
    pub fn take_devtools_toggle_request(&mut self) -> bool {
        core::mem::take(&mut self.pending_devtools_toggle)
    }

    /// 消费并取出待同步的主内容区滚动目标。
    pub fn take_pending_content_scroll(&mut self) -> Option<f32> {
        self.pending_content_scroll.take()
    }

    /// 解析当前生效的图标交互微动效策略（在 `PageId::Icons` 时消费专题区慢放与分类开关旋钮）。
    #[must_use]
    pub fn effective_icon_motion_policy(&self) -> MotionPolicy {
        if self.state.active_page == PageId::Icons {
            let section = pages::icons::ICON_MOTION_SECTION;
            let knobs = self.state.knob_values(
                PageId::Icons,
                section,
                &pages::icons::ICONS_EXAMPLES[section],
            );
            pages::icons::icon_motion_policy_from_knobs(&knobs)
        } else {
            self.content_motion_policy
        }
    }

    /// 导航至 `PageId::Icons` 并滚动定位到「Icon Motion」专题区。
    pub fn navigate_to_icon_motion_section(&mut self) {
        self.navigate(PageId::Icons);
        self.state.content_scroll = 10_000.0;
        self.pending_content_scroll = Some(10_000.0);
        self.state.bump();
    }

    /// 将 `IconMotionController` 实时遥测快照同步至 `DemoState.icon_motion`。
    pub fn sync_icon_motion_telemetry(&mut self) {
        let im = &mut self.state.demo.icon_motion;
        im.active_hover_count = self.icon_motions.active_hover_count();
        im.tracked_slot_count = self.icon_motions.len();
        im.has_continuous = self.icon_motions.has_continuous_animations();
    }

    /// 由宿主运行时接管帧 diff。
    ///
    /// [`crate::runtime_app::GalleryRuntime`] 安装此设置，使场景仅由运行时精确 diff 一次，
    /// 而非此处一次、彼处一次。
    ///
    /// 替换主壳层的真实自更新控制器（供确定性离线测试或自定义发布端点使用）。
    pub fn set_updater(&mut self, mut updater: crate::updater::ShowcaseUpdater) {
        let _ = updater.sync_to_settings(self.state.settings_controller.view_state_mut());
        self.updater = updater;
        self.state.bump();
    }

    /// 配置应用启动阶段是否按 `auto_check` 偏好自动触发后台更新检查。
    pub fn set_updater_startup_auto_check(&mut self, enabled: bool) {
        let updated = self.updater.clone().with_startup_auto_check(enabled);
        self.updater = updated;
    }

    /// 替换主壳层的安装产物运行时桥接器（供确定性测试或 CLI 视觉预览使用）。
    pub fn set_install_artifacts_bridge(
        &mut self,
        bridge: unbound_installer_bridge::InstallArtifactsSettingsBridge,
    ) {
        bridge.sync(self.state.settings_controller.view_state_mut());
        self.install_artifacts_revision = bridge.revision();
        self.install_artifacts = bridge;
        self.state.bump();
    }

    /// 若后台安装产物运行时版本号已推进，同步投影至 [`SettingsViewState::install_artifacts`]。
    pub fn sync_install_artifacts_to_settings(&mut self) -> bool {
        let rev = self.install_artifacts.revision();
        if rev == self.install_artifacts_revision {
            return false;
        }
        self.install_artifacts
            .sync(self.state.settings_controller.view_state_mut());
        self.install_artifacts_revision = rev;
        self.state.bump();
        true
    }

    /// 按 CLI `--install-artifacts-preview` 预设注入隔离的安装产物模拟态并直达设置页。
    pub fn apply_install_artifacts_preview(
        &mut self,
        preset: crate::pages::components::install_artifacts_sandbox::InstallArtifactsSandboxPreset,
        simulate_uac_cancel: bool,
    ) {
        use crate::pages::components::install_artifacts_sandbox::{
            InstallArtifactsSandboxBackend, InstallArtifactsSandboxPreset,
        };
        let bridge = InstallArtifactsSandboxBackend::new(preset, simulate_uac_cancel).into_bridge();
        let _ = bridge.start_probe();
        let _ = bridge.wait_idle(std::time::Duration::from_secs(2));
        if matches!(preset, InstallArtifactsSandboxPreset::WindowsPerMachine) {
            bridge.runtime().stage_toggle("shortcut.start_menu", true);
            bridge
                .runtime()
                .stage_repair("integration.file_associations");
            if simulate_uac_cancel {
                let pending = bridge.runtime().snapshot().pending_operations_vec();
                let _ = bridge.runtime().apply_operations(pending);
                let _ = bridge.wait_idle(std::time::Duration::from_secs(2));
            }
        }
        self.install_artifacts_preview_locked = true;
        self.set_install_artifacts_bridge(bridge);
        if self.state.active_page != PageId::Settings {
            self.page_before_settings = Some(self.state.active_page);
        }
        self.state.active_page = PageId::Settings;
        self.state
            .settings_controller
            .view_state_mut()
            .active_module = if matches!(preset, InstallArtifactsSandboxPreset::Unavailable) {
            unbound_settings::SettingsModuleId::Custom(
                unbound_settings::STANDARD_GENERAL_MODULE_ID.to_owned(),
            )
        } else {
            unbound_settings::SettingsModuleId::Builtin(
                unbound_settings::BuiltinSettingsModule::Installation,
            )
        };
        self.state.content_scroll = 0.0;
        self.sync_settings_nav_pane_collapse(self.layout.viewport);
        self.state.bump();
    }

    /// 导航至设置页的内置 `Updates` 模块。
    pub fn open_updates_settings(&mut self) {
        if self.state.active_page != PageId::Settings {
            self.page_before_settings = Some(self.state.active_page);
        }
        self.state.active_page = PageId::Settings;
        self.state
            .settings_controller
            .view_state_mut()
            .active_module = unbound_settings::SettingsModuleId::Builtin(
            unbound_settings::BuiltinSettingsModule::Updates,
        );
        self.state.content_scroll = 0.0;
        self.sync_settings_nav_pane_collapse(self.layout.viewport);
        self.state.bump();
    }

    /// 切入 `PageId::Settings` 时强制锁定外层 `NavigationView` 为不可展开的 48px `LeftCompact` 紧凑轨，
    /// 离开设置页时恢复进入前的展开状态，确保全周期遵守 ADR-0114 §6 单宽侧栏契约。
    fn sync_settings_nav_pane_collapse(&mut self, viewport: Rect) {
        let viewport_rect = Rect::new(
            0.0,
            0.0,
            viewport.size.x.max(320.0),
            viewport.size.y.max(240.0),
        );
        let nav_desc = build_navigation_view_desc(
            &self.state,
            viewport_rect,
            None,
            self.nav_view.is_pane_open,
        );
        if self.state.active_page == PageId::Settings {
            let first_entry = self.nav_pane_open_before_settings.is_none();
            if first_entry {
                self.nav_pane_open_before_settings = Some(self.nav_view.is_pane_open);
            }
            if first_entry || self.nav_view.is_pane_open {
                self.nav_view.sync_viewport(&nav_desc, viewport_rect.size.x);
                if self.nav_view.is_pane_open {
                    self.nav_view.set_pane_open(false, &nav_desc);
                }
                self.nav_view.snap_animations(&nav_desc);
                self.drain_navigation_view_events();
            }
        } else {
            self.page_before_settings = None;
            if let Some(was_open) = self.nav_pane_open_before_settings.take() {
                self.nav_view.sync_viewport(&nav_desc, viewport_rect.size.x);
                self.nav_view.set_pane_open(was_open, &nav_desc);
                self.nav_view.snap_animations(&nav_desc);
                self.drain_navigation_view_events();
            }
        }
    }

    /// 应用正常退出临界区钩子：交接已暂存待应用的更新事务。
    pub fn on_app_exit(
        &self,
    ) -> unbound_updater_ui::UpdaterResult<Option<unbound_updater_ui::ExternalUpdaterLaunchPlan>>
    {
        self.updater.on_exit()
    }

    pub fn set_external_diff(&mut self, external: bool) {
        self.external_diff = external;
    }

    /// `point` 是否为可拖拽的标题栏背景。
    ///
    /// 运行时负责解析悬停，因此调用方将其传入：窗口按钮上的点属于点击，而非拖拽。
    ///
    #[must_use]
    pub fn is_titlebar_drag(&self, point: Vec2, hovered: Option<u64>) -> bool {
        self.layout.top_bar.contains_point(point) && hovered.is_none()
    }

    /// 外壳当前使用的调色板。
    #[must_use]
    pub fn palette(&self) -> Palette {
        gallery::palette()
    }

    /// 当前帧与自定义标题栏双向同步的 `NavigationView` 快照（ADR-0026）。
    /// 返回当前帧 showcase 全部可滚动区域（按外层→内层顺序排列，供运行时统一接管滚动条、滚轮链与中键自动滚动）。
    #[must_use]
    pub fn scroll_areas(&self) -> Vec<unbound_widgets::ScrollableArea> {
        let mut areas = Vec::new();
        // 1. 主内容页面视口（覆盖 Home、全部组件页及各演示页；Inspector 与模块化 Settings 页由其内部分栏滚动）。
        if self.state.page_template() != PageTemplate::Inspector
            && self.state.active_page != PageId::Settings
        {
            if let Some(page) = self.page_layout.as_ref() {
                let max_scroll = content_max_scroll(&self.layout, page);
                let content_h = self.layout.content.size.y + max_scroll;
                areas.push(
                    unbound_widgets::ScrollableArea::vertical(
                        CONTENT_SCROLL_AREA_ID,
                        self.layout.content,
                        content_h,
                        unbound_widgets::ScrollPersistence::persist("showcase/content"),
                    )
                    .with_synthesize_scrollbar(false),
                );
            }
        }
        // 2. 左侧边栏 NavigationView 菜单区。
        let nav_vp = self.nav_layout.menu_viewport_rect;
        if nav_vp.width() > 0.0 && nav_vp.height() > 0.0 {
            let nav_content_h = self
                .nav_layout
                .menu_content_height
                .max(nav_vp.height() + self.nav_view.scroll_max);
            areas.push(
                unbound_widgets::ScrollableArea::vertical(
                    NAV_SCROLL_AREA_ID,
                    nav_vp,
                    nav_content_h,
                    unbound_widgets::ScrollPersistence::persist("showcase/nav"),
                )
                .with_synthesize_scrollbar(false),
            );
        }
        // 3. 页面内嵌演示虚拟列表卡片（后注册于外层页面，优先命中且触边后自动向主页面冒泡滚轮链）。
        for &(zone_rect, tag) in &self.scroll_zones {
            if tag == 1 || tag == 5 {
                let card = usize::from(tag == 5);
                let total_h = self.list_total(card) as f32 * self.list_row_height(card);
                areas.push(
                    unbound_widgets::ScrollableArea::vertical(
                        LIST_SCROLL_AREA_IDS[card],
                        zone_rect,
                        total_h,
                        unbound_widgets::ScrollPersistence::Ephemeral,
                    )
                    .with_synthesize_scrollbar(false),
                );
            }
        }
        // 4. Parity 检视台左侧用例列表。
        if self.state.active_page == PageId::Parity {
            if let Some(pane) = self.state.parity_inspector.list_pane_rect.get() {
                let max_scroll = self
                    .state
                    .parity_inspector
                    .list_scrollbar
                    .get()
                    .map_or(0.0, |bar| bar.max_scroll);
                areas.push(
                    unbound_widgets::ScrollableArea::vertical(
                        PARITY_LIST_SCROLL_AREA_ID,
                        pane,
                        pane.size.y + max_scroll,
                        unbound_widgets::ScrollPersistence::persist("showcase/parity-list"),
                    )
                    .with_synthesize_scrollbar(false),
                );
            }
        }
        // 5. 顶栏全局 SearchBox 下拉浮层（显式声明 Ephemeral，由运行时接管滚轮与滚动条）。
        if let Some(search_area) = self.search_scroll_area.as_ref() {
            areas.push(search_area.clone());
        }
        areas
    }

    pub fn nav_title_bar_sync(&self) -> NavigationViewTitleBarSync {
        let desc = build_navigation_view_desc(
            &self.state,
            self.layout.viewport,
            None,
            self.nav_view.is_pane_open,
        );
        self.nav_view.title_bar_sync(&desc)
    }

    /// 构建与当前顶栏尺寸及最大化状态对齐的 [`WindowCaptionButtons`] 描述符（ADR-0029）。
    #[must_use]
    pub fn window_caption_buttons_desc(&self) -> WindowCaptionButtons {
        window_caption_buttons_desc(self.layout.top_bar, self.window_maximized)
    }

    /// 计算当前顶栏窗口控制按钮组的几何布局。
    #[must_use]
    pub fn window_caption_buttons_layout(&self) -> WindowCaptionButtonsLayout {
        self.window_caption_buttons_desc()
            .layout(self.layout.top_bar)
    }

    /// 导出当前帧对齐 `FrameHitMetrics` 的统一窗口控制按钮热区契约（ADR-0029）。
    #[must_use]
    pub fn window_caption_hit_contract(&self) -> WindowCaptionFrameHitContract {
        self.window_caption_buttons_layout().frame_hit_contract()
    }

    /// 消费并映射 `NavigationViewState` 产生的强类型事件队列。
    fn drain_navigation_view_events(&mut self) {
        let events = self.nav_view.drain_events();
        for event in events {
            match event {
                NavigationViewEvent::ItemInvoked { item_id, .. } => match target::decode(item_id) {
                    Some(Target::NavPage(page)) => {
                        let target_page = PageId::from_index(page as usize);
                        self.navigate_internal(target_page, item_id);
                    }
                    Some(Target::NavCategory(cat_idx)) => {
                        if let Some(cat) = ControlCategory::from_index(cat_idx as usize) {
                            self.navigate_to_category(Some(cat));
                        }
                    }
                    Some(Target::NavComponent(index)) => {
                        if let Some(&id) = WidgetCatalogId::ALL.get(index as usize) {
                            self.navigate_to_component(id);
                        }
                    }
                    Some(Target::Footer(index)) => {
                        let target_page = if index == 0 {
                            PageId::Telemetry
                        } else {
                            PageId::Settings
                        };
                        self.navigate_internal(target_page, item_id);
                    }
                    _ => {}
                },
                NavigationViewEvent::PaneOpening
                | NavigationViewEvent::PaneClosing
                | NavigationViewEvent::DisplayModeChanged { .. }
                | NavigationViewEvent::Expanding { .. }
                | NavigationViewEvent::Collapsed { .. }
                | NavigationViewEvent::SelectionChanged { .. }
                | NavigationViewEvent::BackRequested
                | NavigationViewEvent::SearchRequested { .. } => {
                    self.state.bump();
                }
            }
        }
    }

    /// 惰性从磁盘恢复 `TextRender` 页持久化状态（仅在启动页或首次切入该页时执行一次读盘）。
    pub fn ensure_text_render_restored(&mut self) {
        if self.text_render_restored {
            return;
        }
        self.text_render_restored = true;
        if let Some(restored) = crate::pages::text_render::TextRenderPageState::try_restore() {
            let report = self.state.text_render.report.clone();
            self.state.text_render = restored;
            self.state.text_render.report = report;
        }
    }

    fn navigate_internal(&mut self, page: PageId, nav_item_id: u64) {
        if page == PageId::TextRender {
            self.ensure_text_render_restored();
        }
        if page == PageId::Settings && self.state.active_page != PageId::Settings {
            self.page_before_settings = Some(self.state.active_page);
        }
        self.state.navigate(page);
        self.nav_view.selected_item_id = Some(nav_item_id);
        self.sync_settings_nav_pane_collapse(self.layout.viewport);
        self.sync_shell_content_host(NavigationViewPaneDisplayMode::Auto, true);
        self.state.blur_editors();
        self.state.search.clear_query();
        self.state.demo.modal_open = false;
        self.state.demo.dropdown_open = false;
        self.state.lang_dropdown_open = false;
        self.state.zoom_dropdown_open = false;
        self.state.text_render.family_dropdown_open = false;
        self.state.text_render.weight_dropdown_open = false;
        self.pending_focus = Some(nav_item_id);
    }

    /// 导航并关闭瞬态表面。
    pub fn navigate(&mut self, page: PageId) {
        let item_id = match page {
            PageId::Telemetry => target::id(Target::Footer(0)),
            PageId::Settings => target::id(Target::Footer(1)),
            _ => target::id(Target::NavPage(page.index() as u8)),
        };
        self.navigate_internal(page, item_id);
    }

    /// 导航至指定功能分类索引页（`None` 表示全部控件总览页）。
    pub fn navigate_to_category(&mut self, category: Option<ControlCategory>) {
        self.state.navigate_to_category(category);
        let item_id = match category {
            Some(cat) => target::id(Target::NavCategory(cat.index() as u8)),
            None => target::id(Target::NavPage(PageId::Components.index() as u8)),
        };
        self.nav_view.selected_item_id = Some(item_id);
        self.sync_settings_nav_pane_collapse(self.layout.viewport);
        self.sync_shell_content_host(NavigationViewPaneDisplayMode::Auto, true);
        self.state.blur_editors();
        self.state.search.clear_query();
        self.state.demo.modal_open = false;
        self.state.demo.dropdown_open = false;
        self.state.lang_dropdown_open = false;
        self.state.zoom_dropdown_open = false;
        self.state.text_render.family_dropdown_open = false;
        self.state.text_render.weight_dropdown_open = false;
        self.pending_focus = Some(item_id);
    }

    /// 导航至指定目录控件的独立详情页，并自动展开其所属分类节点。
    pub fn navigate_to_component(&mut self, id: unbound_widgets::WidgetCatalogId) {
        self.state.navigate_to_component(id);
        let cat_node = target::id(Target::NavCategory(id.category().index() as u8));
        if !self.nav_view.expanded_item_ids.contains(&cat_node) {
            self.nav_view.expanded_item_ids.push(cat_node);
        }
        let item_id = target::id(Target::NavComponent(id as u8));
        self.nav_view.selected_item_id = Some(item_id);
        self.sync_settings_nav_pane_collapse(self.layout.viewport);
        self.sync_shell_content_host(NavigationViewPaneDisplayMode::Auto, true);
        self.state.blur_editors();
        self.state.search.clear_query();
        self.state.demo.modal_open = false;
        self.state.demo.dropdown_open = false;
        self.state.lang_dropdown_open = false;
        self.state.zoom_dropdown_open = false;
        self.state.text_render.family_dropdown_open = false;
        self.state.text_render.weight_dropdown_open = false;
        self.pending_focus = Some(item_id);
    }

    /// 像等价的指针或键盘手势一样应用无障碍动作。
    /// OS 适配器以引擎词汇表传回动作，因此 reducer 路径与点击相同——
    /// 辅助技术用户无法触及鼠标用户无法触及的代码路径。
    ///
    ///
    pub fn apply_a11y(
        &mut self,
        node: u64,
        action: unbound_a11y::A11yAction,
        value: Option<String>,
    ) {
        use unbound_a11y::A11yAction;
        match action {
            A11yAction::Click => {
                if let Some(target) = target::decode(node) {
                    let position = self.pointer;
                    self.click_target(target, position);
                }
            }
            A11yAction::Focus => {
                if target::decode(node).is_some() {
                    self.pending_focus = Some(node);
                    self.state.bump();
                }
            }
            A11yAction::Blur => {
                self.pending_blur = true;
                self.state.bump();
            }
            A11yAction::SetValue => {
                if let Some(value) = value {
                    if self.state.search.focused {
                        self.state.search.edit.set_text(value);
                        self.state.search.cache.invalidate();
                        self.state.bump();
                    } else if self.state.demo.text.focused {
                        self.state.demo.text.edit.set_text(value);
                        self.state.bump();
                    }
                }
            }
            // 递增 / 递减需要控件的范围，该范围位于页面描述中；演示目前尚无此类描述符。
            //
            _ => {}
        }
    }

    /// 写入平台能力探测结果并立即重新解析后景计划。
    ///
    /// 宿主在创建首条交换链之前调用，使首帧即落到正确的后景路径；
    /// 返回后景计划是否发生变化。
    pub fn set_backdrop_capabilities(
        &mut self,
        windows_build: Option<u32>,
        premultiplied_alpha_supported: bool,
    ) -> bool {
        self.state.windows_build = windows_build;
        self.state.premultiplied_alpha_supported = premultiplied_alpha_supported;
        self.sync_backdrop_plan()
    }

    /// 写入 accent policy 通道的可用性并立即重新解析后景计划。
    ///
    /// 它与 [`Self::set_backdrop_capabilities`] 分开：该能力只影响亚克力自定义
    /// 色调子档，不能混进其它材质的门槛。返回后景计划是否发生变化。
    pub fn set_backdrop_accent_capability(&mut self, available: bool) -> bool {
        if !self.state.set_backdrop_accent_capability(available) {
            return false;
        }
        self.sync_backdrop_plan()
    }

    /// 按当前能力重新解析后景计划；变化时写入实际生效组合并请求重建。
    ///
    /// 实际生效的材质与来源由能力探测和用户选择共同决定，页面只读取解析结果，
    /// 不自行推导。返回计划是否发生变化：宿主据此重新下发清屏 alpha 与系统材质请求。
    pub fn sync_backdrop_plan(&mut self) -> bool {
        let window = self
            .state
            .window_screen_rect
            .map(|rect| unbound_backdrop::PixelRect::new(rect.x, rect.y, rect.width, rect.height));
        let plan = BackdropPlan::derive(unbound_backdrop::BackdropInputs {
            selection: self.state.backdrop_selection,
            windows_build: self.state.windows_build,
            premultiplied_alpha_supported: self.state.premultiplied_alpha_supported,
            accent_policy_export: self.state.accent_policy_export,
            accent_tint_argb: self.state.backdrop_accent_tint,
            window_screen_rect: window,
            primary_screen_rect: unbound_backdrop::primary_screen_rect(),
            primary_screen_scale: unbound_backdrop::primary_screen_scale(),
            dark: crate::theme::is_dark(self.state.theme),
            self_drawn_ready: self.mica.visible(),
            strength: self.state.backdrop_strength,
            window_active: self.state.window_active,
        });
        let plan_changed = plan != self.state.backdrop_plan;
        self.state.backdrop_combination = BackdropCombination {
            material: plan.material_kind,
            source: plan.source,
            fallback: plan.fallback,
            unavailable: plan.unavailable,
        };
        self.state.backdrop_plan = plan;
        if plan_changed {
            self.state.bump();
        }
        plan_changed
    }

    /// 根背景是否必须透明。
    ///
    /// 后景计划已经根据实际路径与自绘纹理就绪状态给出结论；宿主不再自行
    /// 组合「原生路径 || 纹理可见」，避免两处规则漂移。
    #[must_use]
    pub fn root_background_transparent(&self) -> bool {
        let bg =
            unbound_settings::store_background_settings(self.state.settings_controller.store());
        let live_motion_active =
            bg.mode == unbound_theme::BackgroundMode::LiveMotion && bg.opacity > 0.001;
        self.state.backdrop_plan.root_background_transparent || live_motion_active
    }

    /// 是否需要针对此交互快照重建场景。
    ///
    /// 悬停、按压或焦点变化会重绘控件但不会移动任何元素，
    /// 因此快照未变的帧直接复用上一帧场景而非重建。`force` 来自运行时：
    /// 显式的 `AppRuntime::invalidate` 即使在无元素移动时也会触发重建。
    ///
    #[must_use]
    pub fn needs_rebuild(&self, viewport: (f32, f32), inter: &Interaction, force: bool) -> bool {
        force
            || self.last_revision != self.state.revision
            || self.last_hover != inter.hovered
            || self.last_pressed != inter.pressed
            || self.last_focus != inter.focused
            || self.last_focus_visible != inter.focus_visible
            || self.last_viewport != viewport
            || !self.nav_view.pane_width_spring.is_settled()
            || !self.nav_view.overlay_progress_spring.is_settled()
            || !self.nav_view.indicator_pos_spring.is_settled()
            || !self.nav_view.indicator_len_spring.is_settled()
    }

    /// 上次重建中发生变化的图元范围。
    ///
    /// 空列表表示“整个场景已变化”。非空列表指明渲染器需修补进缓冲池的切片。
    ///
    #[must_use]
    pub fn dirty_ranges(&self) -> &[(u32, u32)] {
        &self.dirty_ranges
    }

    /// 宿主已上传待处理切片：丢弃它们。
    ///
    /// `dirty_ranges` 在两次上传之间的每次重建中累积，因此唯有宿主知道数据何时真正到达 GPU。
    ///
    pub fn mark_uploaded(&mut self) {
        self.dirty_ranges.clear();
    }

    /// 当前帧的布局统计信息。
    ///
    /// 当本帧无需重新布局时 `nodes_visited` 为零。
    #[must_use]
    pub fn layout_stats(&self) -> LayoutStats {
        self.frame_layout_stats
    }

    /// 单个控件拥有的图元范围 `[start, end)`。
    ///
    /// 手绘外壳控件与发射器控件都会注册该范围，因此脏切片总能归因到所属控件。
    ///
    #[must_use]
    pub fn span_of(&self, node: u64) -> Option<(u32, u32)> {
        self.node_spans.get(&node).copied()
    }

    /// 按节点标识索引的每个控件的图元范围。
    #[must_use]
    pub fn node_spans(&self) -> &rustc_hash::FxHashMap<u64, (u32, u32)> {
        &self.node_spans
    }

    /// 本帧实际运行的真实控件发射器。
    ///
    /// Showcase 覆盖率门禁读取此集合，以证明每个目录组件都由真实演示承载，而非手绘仿制品。
    ///
    #[must_use]
    pub fn emitted_widgets(&self) -> &rustc_hash::FxHashSet<unbound_widgets::WidgetCatalogId> {
        &self.emitted_widgets
    }

    /// 布局树求解出的页面几何信息。
    #[must_use]
    pub fn page_layout(&self) -> Option<&PageLayout> {
        self.page_layout.as_ref()
    }

    /// 作为重布局边界的卡片数量。
    ///
    /// 卡片尺寸固定，其内部任何内容都无法改变它：页面可在不触及卡片的情况下重新求解。
    ///
    #[must_use]
    pub fn relayout_boundary_count(&self) -> usize {
        self.tree.card_boundary_count()
    }

    /// 当前场景的上传代次。
    ///
    /// 代次未推进时 GPU 跳过上传，因此宿主必须在场景重建时精确推进它。
    /// 将其绑定到重建本身正是点击能够显示在屏幕上的原因：宿主不可能“忘记”递增。
    ///
    ///
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 布局所依赖的输入。
    fn layout_key(&self, viewport: (f32, f32), nav_width: f32) -> LayoutKey {
        let page = self.state.active_page;
        let mut code_mask = [0u64; 3];
        for (index, _) in page.examples().iter().enumerate() {
            if self.state.code_open(page, index as u8) && index < 192 {
                code_mask[index / 64] |= 1u64 << (index % 64);
            }
        }
        let origin_filter = match self.state.control_origin_filter {
            None => 0,
            Some(ControlClass::Baseline) => 1,
            Some(ControlClass::Community) => 2,
            Some(ControlClass::Exclusive) => 3,
        };
        LayoutKey {
            width: viewport.0.to_bits(),
            height: viewport.1.to_bits(),
            nav_width: nav_width.to_bits(),
            page: page.index() as u8,
            locale: self.state.locale.index() as u8,
            active_component: self.state.active_component.map_or(u16::MAX, |id| id as u16),
            active_category: self
                .state
                .active_category
                .map_or(u8::MAX, |cat| cat.index() as u8),
            nav_tree_mode: match self.state.nav_tree_mode {
                crate::state::NavTreeMode::ByCategory => 0,
                crate::state::NavTreeMode::ByOrigin => 1,
            },
            active_origin: self.state.active_origin.map_or(u8::MAX, |o| o as u8),
            origin_filter,
            specific_origin_filter: self
                .state
                .control_specific_origin_filter
                .map_or(0, |o| o as u8 + 1),
            include_planned: self.state.include_planned_controls,
            active_roadmap: self.state.active_roadmap.map_or(u16::MAX, |i| i as u16),
            home_quick_tab: self.state.home_quick_tab,
            code_mask,
            parity_cases: self
                .state
                .demo
                .parity_report
                .as_ref()
                .map_or(u32::MAX, |report| report.cases.len() as u32),
        }
    }

    /// 无条件重建（独立/离线模式，使用 `self.labels.icon_atlas`）。
    pub fn rebuild(&mut self, viewport: (f32, f32), inter: Interaction) {
        self.rebuild_inner(viewport, inter, None);
    }

    /// 无条件重建并复用运行时共享图标图集（ADR-0078 单窗口单一图标图集真相源）。
    pub fn rebuild_with_icon_atlas(
        &mut self,
        viewport: (f32, f32),
        inter: Interaction,
        icon_atlas: &mut unbound_icons::IconAtlas,
    ) {
        self.rebuild_inner(viewport, inter, Some(icon_atlas));
    }

    fn rebuild_inner(
        &mut self,
        viewport: (f32, f32),
        inter: Interaction,
        shared_icon_atlas: Option<&mut unbound_icons::IconAtlas>,
    ) {
        let (width, height) = viewport;
        let viewport_rect = Rect::new(0.0, 0.0, width.max(320.0), height.max(240.0));
        let hover = inter.hovered;
        let pressed = inter.pressed;
        let nav_hovered = hover.filter(|&id| is_nav_item_node(id));
        let mut nav_desc = build_navigation_view_desc(
            &self.state,
            viewport_rect,
            nav_hovered,
            self.nav_view.is_pane_open,
        );
        self.nav_view.sync_viewport(&nav_desc, viewport_rect.size.x);
        self.drain_navigation_view_events();
        self.sync_settings_nav_pane_collapse(viewport_rect);
        // 视口档位切换或进入/离开设置页若引起 `is_pane_open` 改变，立即同步顶部切换条槽位让位高度。
        nav_desc.rect = nav_body_rect(viewport_rect, self.nav_view.is_pane_open);
        self.nav_view.hovered_item_id = nav_hovered;
        let pre_nav_layout = nav_desc.compute_layout(&self.nav_view);
        self.nav_view.scroll_max = (pre_nav_layout.menu_content_height
            - pre_nav_layout.menu_viewport_rect.height())
        .max(0.0);
        self.nav_view.scroll_offset = self
            .nav_view
            .scroll_offset
            .clamp(0.0, self.nav_view.scroll_max);
        let active_nav_pane = pre_nav_layout
            .overlay_rect
            .unwrap_or(pre_nav_layout.pane_rect);
        let hover_on_nav_bar = matches!(
            hover,
            Some(id) if id == NAV_SCROLLBAR_THUMB_NODE || id == NAV_SCROLLBAR_TRACK_NODE
        );
        let pane_hovered = active_nav_pane.contains_point(self.pointer)
            || nav_hovered.is_some()
            || hover_on_nav_bar;
        self.nav_view.set_pane_hovered(pane_hovered);
        let bar_hovered = hover_on_nav_bar
            || nav_desc
                .menu_scrollbar_desc(&pre_nav_layout, &self.nav_view, false)
                .is_some_and(|bar| {
                    bar.is_visible() && bar.track_rect().contains_point(self.pointer)
                });
        self.nav_view.set_scrollbar_hovered(bar_hovered);
        let nav_sync = self.nav_view.title_bar_sync(&nav_desc);

        let raw_nav_width = pre_nav_layout.pane_rect.width();
        let scale = self.effective_scale.max(0.5);
        // 在布局求解前将侧边栏宽度对齐到物理像素网格，使 `layout.nav` 与 `layout.content` 的分界线在动画过程中不会出现亚像素往返跳变。
        let nav_width = if self.state.pixel_snap {
            (raw_nav_width * scale).round() / scale
        } else {
            raw_nav_width
        };
        let palette = gallery::palette();
        // 云母已覆盖整窗（或原生材质从客户区透出）时根背景必须透明，
        // 否则不透明底色会把后景盖住。
        let mica_visible = self.root_background_transparent();
        // 对照报告在布局求解前载入：舞台高度取决于用例数，先拿到用例数再求解，
        // 才能在进入报告页的首帧就得到完整滚动范围，而不是等到某次悬停才补一次重排。
        if self.state.active_page == PageId::Parity {
            self.state.demo.poll_parity(&mut self.labels.engine);
            if let Some(report) = self.state.demo.parity_report.as_ref() {
                if report.error.is_none() {
                    self.state.parity_inspector.auto_focus_for_report(report);
                }
            }
        }
        // 布局树拥有几何信息：标题栏、导航窗格与页面均由树求解，而非手算测量。
        //
        //
        // 仅当发生*移动*的要素变化时才求解布局。悬停、按压或焦点变化会重绘控件
        // 但不移动任何元素，因此不得付出布局开销。
        //
        let key = self.layout_key(viewport, nav_width);
        if key != self.layout_key {
            self.layout_key = key;
            self.layout = self.tree.solve(&self.state, viewport_rect, nav_width);
            self.frame_layout_stats = self.tree.stats();
        } else {
            self.frame_layout_stats = LayoutStats::default();
        }
        let layout = self.layout;
        let content_height = self.tree.content_height();
        let max_content_scroll = if self.state.page_template() == PageTemplate::Inspector
            || self.state.active_page == PageId::Settings
        {
            0.0
        } else {
            (content_height - layout.content.size.y + 48.0).max(0.0)
        };
        self.state.content_scroll = self.state.content_scroll.clamp(0.0, max_content_scroll);
        let page_layout = self
            .tree
            .page_layout(&self.state, self.state.content_scroll);
        if self.state.active_page == PageId::ListView {
            for card in 0..2 {
                let row_h = self.list_row_height(card);
                let total = self.list_total(card);
                let overscan_knob = if card == 0 { 2 } else { 1 };
                let overscan_spec = PageId::ListView.examples()[card].knobs[overscan_knob];
                let overscan =
                    self.state
                        .knob(PageId::ListView, card, overscan_knob, &overscan_spec)
                        >= 0.5;
                let overscan_screens = if overscan { 0.25 } else { 0.0 };
                let vlist = &mut self.state.demo.virtual_lists[card];
                if (vlist.row_height() - row_h).abs() > 0.01 {
                    *vlist = unbound_world::virtualize::VirtualList::new(row_h, overscan_screens);
                }
                let viewport_h = page_layout
                    .cards
                    .get(card)
                    .map(|c| (c.stage.size.y - 38.0).max(1.0))
                    .unwrap_or(262.0);
                let scroll = self.state.demo.list_scroll[card].max(0.0);
                self.state.demo.virtual_updates[card] = vlist.update(scroll, viewport_h, total);
            }
        } else if self.state.active_page == PageId::Assets {
            self.state.demo.poll_assets(&mut self.labels.engine);
        }

        // 上一帧场景保留一帧：与新场景做 diff 可告知渲染器哪些图元实际发生了变化。
        //
        let previous = std::mem::replace(&mut self.scene, gallery::Gallery::new());
        let focused = inter.focused;
        let scale = self.effective_scale;
        let pixel_snap = self.state.pixel_snap;
        // 图集时钟每次重建都会推进，独立于上传代次：代次仅在场景*形状*变化时推进，
        // 而驱逐顺序必须在每一帧前进。
        //
        self.atlas_clock = self.atlas_clock.wrapping_add(1);
        let atlas_clock = self.atlas_clock;
        // 上下文菜单属于浮层状态而非页面状态，必须在把 `self` 拆成
        // 绘制所需的字段之前取出描述符，否则绘制阶段拿不到菜单几何。
        let editor_menu = if self.editor_menu_open() {
            self.editor_menu_desc()
                .map(|desc| (desc, self.menu.menu.highlighted))
        } else {
            self.editor_menu_hover_popover.close();
            None
        };
        self.sync_shell_content_host(nav_desc.pane_display_mode, false);
        let page_transition_transform = self.content_host.transition().current_transform();
        let mut search_desc = self.search_box_desc();
        search_desc.rect = layout.search;
        if self.state.active_page == PageId::TextRender {
            self.ensure_text_render_restored();
        }
        let GalleryApp {
            scene,
            surface_context,
            labels,
            state,
            nav_view,
            tooltip,
            search_scroll_area,
            search_overlay_bounds,
            updater,
            updater_badge_phase,
            editor_menu_hover_popover,
            ..
        } = self;
        labels.set_raster_scale(scale);
        // 字形槽位按最近最少使用帧进行驱逐。若无此时钟推进，所有槽位看起来一样旧，
        // 导致满载的图集永远驱逐左上角相同的那几个字形。
        //
        labels.cache.begin_frame(atlas_clock);
        // 仅向共享字形缓存同步位图级与报告状态，不修改全局 `labels.engine` 塑形设置，
        // 避免 TextRender 页面的字距/行高/连字等预览参数污染首页、顶栏与其他页面。
        labels
            .cache
            .apply_settings(&state.text_render.settings, None);
        state.text_render.report = labels.cache.report();
        state.text_render.settings.raster_backend = state.text_render.report.backend;
        let high_contrast = unbound_settings::store_effective_theme_kind(
            state.settings_controller.store(),
            state.system_dark,
        ) == unbound_theme::ThemeKind::HighContrast;
        let icon_motion_policy = if state.active_page == PageId::Icons {
            let section = pages::icons::ICON_MOTION_SECTION;
            let knobs = state.knob_values(
                PageId::Icons,
                section,
                &pages::icons::ICONS_EXAMPLES[section],
            );
            pages::icons::icon_motion_policy_from_knobs(&knobs)
        } else {
            self.content_motion_policy
        };
        self.icon_motion_frame = self.icon_motion_frame.wrapping_add(1);
        let icon_motion_frame = self.icon_motion_frame;
        self.icon_motions.begin_frame(icon_motion_frame);
        let mut canvas = Canvas::new(
            scene,
            labels,
            &palette,
            (layout.viewport.size.x, layout.viewport.size.y),
            focused,
            hover,
            pressed,
            scale,
            pixel_snap,
        )
        .with_high_contrast(high_contrast)
        .with_surface_context(*surface_context)
        .with_focus_visible(inter.focus_visible)
        .with_icon_motion(&mut self.icon_motions, icon_motion_policy);
        if let Some(icon_atlas) = shared_icon_atlas {
            canvas = canvas.with_shared_icon_atlas(icon_atlas);
        }
        let nav_focused_item = focused.filter(|&id| {
            matches!(
                target::decode(id),
                Some(
                    Target::NavPage(_)
                        | Target::NavCategory(_)
                        | Target::NavComponent(_)
                        | Target::NavOrigin(_)
                        | Target::NavRoadmap(_)
                        | Target::NavLabGroup(_)
                        | Target::Footer(_)
                )
            )
        });
        nav_view.focused_item_id = if inter.focus_visible {
            nav_focused_item
        } else {
            None
        };
        let nav_control_state = ControlState {
            focused: nav_focused_item.is_some(),
            focus_visible: nav_focused_item.is_some() && inter.focus_visible,
            ..ControlState::default()
        };
        let nav_output = {
            let mut text_ctx = canvas.text_ctx(atlas_clock);
            emit_navigation_view(
                NAV_VIEW_NODE,
                &nav_desc,
                nav_control_state,
                nav_view,
                &mut text_ctx,
            )
        };
        let resolved_nav_layout = nav_output.layout.clone();
        let bg_settings =
            unbound_settings::store_background_settings(state.settings_controller.store());
        let page_bg_mode =
            unbound_settings::store_page_background_mode(state.settings_controller.store());
        let page_transparent = unbound_settings::resolve_page_transparent_background(
            page_bg_mode,
            bg_settings.mode,
            state.theme,
            mica_visible,
        );
        draw_background(&mut canvas, &layout, mica_visible, &bg_settings);
        // NavigationView 前 2 个图元为窗格透明底与圆角内容区容器，紧随根背景之后、早于顶栏与页面内容发射，
        // 确保 `Token::NAV_CONTENT_BG` 严格处于最底层内容底板，避免遮挡低深度 `BoxSurface`；
        // 其余窗格行、Overlay 浮层与子菜单 Flyout 在页面内容之上发射，确保紧凑/极简浮层覆盖页面。
        draw_navigation_view_shell_backdrop(
            &mut canvas,
            &nav_output.output,
            &layout,
            page_transparent,
        );
        let mut search_output = WidgetOutput::default();
        canvas.landmark_scope(
            unbound_input::ScopeId::from_raw(SHOWCASE_TOP_BAR_LANDMARK_SCOPE),
            |canvas| {
                search_output = draw_top_bar(
                    canvas,
                    state,
                    &layout,
                    &search_desc,
                    self.window_maximized,
                    nav_sync,
                    atlas_clock,
                );
            },
        );
        *search_scroll_area = search_output.scroll_areas.first().cloned();
        let page_focus_start = canvas.focus_cursor();
        canvas.landmark_scope(
            unbound_input::ScopeId::from_raw(SHOWCASE_CONTENT_LANDMARK_SCOPE),
            |canvas| {
                let page_prim_start = canvas.span_start();
                draw_page(canvas, state, &layout, &page_layout);
                apply_page_transition_transform(
                    &mut canvas.scene.primitives[page_prim_start..],
                    page_transition_transform,
                );
                draw_shell_update_banner(canvas, state, &layout, updater);
            },
        );
        let nav_focus_start = canvas.focus_cursor();
        draw_navigation_view_pane(&mut canvas, &nav_output.output, &resolved_nav_layout);
        // 保持绘制 Z 序（侧边栏浮层在页面之上）不变，同时将逻辑焦点树与 F6 地标顺序锁定为：
        // 标题栏/工具栏 → 侧边栏导航 → 主内容区。
        canvas.swap_focus_segments(page_focus_start, nav_focus_start);
        draw_shell_update_badge(
            &mut canvas,
            &layout,
            &resolved_nav_layout,
            updater,
            *updater_badge_phase,
        );
        draw_sidebar_grouping_switcher(&mut canvas, state, &layout, &resolved_nav_layout, nav_view);
        draw_hud(&mut canvas, state, &layout, page_layout.cards.len());
        *search_overlay_bounds = emit_showcase_search_overlay(
            &mut canvas,
            state,
            &search_desc,
            &layout,
            search_output.overlays.into_iter().next(),
        );
        draw_top_bar_dropdowns(&mut canvas, state, &layout);
        draw_editor_menu(&mut canvas, editor_menu.as_ref(), editor_menu_hover_popover);
        let tooltip_hover = if !state.search.focused
            && !state.lang_dropdown_open
            && !state.zoom_dropdown_open
            && editor_menu.is_none()
        {
            tooltip_target_of(
                state,
                updater,
                &layout,
                &resolved_nav_layout,
                Some(&page_layout),
                self.window_maximized,
                canvas.labels,
                hover,
            )
            .and(hover)
        } else {
            None
        };
        let tooltip_timer_desc =
            unbound_widgets::tooltip::TooltipDesc::new(Rect::ZERO, layout.viewport, Vec2::ZERO);
        let _ = tooltip.update(&tooltip_timer_desc, tooltip_hover, 0.0);
        if tooltip.visible() {
            draw_top_bar_tooltip(
                &mut canvas,
                state,
                updater,
                &layout,
                &resolved_nav_layout,
                Some(&page_layout),
                self.window_maximized,
                tooltip_hover,
            );
        }
        let output = canvas.finish();
        self.icon_motions.gc_unseen(icon_motion_frame);
        state.demo.icon_motion.active_hover_count = self.icon_motions.active_hover_count();
        state.demo.icon_motion.tracked_slot_count = self.icon_motions.len();
        state.demo.icon_motion.has_continuous = self.icon_motions.has_continuous_animations();
        let scrollbar = content_scrollbar(&layout, &page_layout);
        let scene_len = scene.primitives.len() as u32;
        let draw_calls = 4 + u32::from(!scene.clips.is_empty());
        let _ = output.glyph_count;

        // 场景需要传输多少数据决定了帧的上传方式：仅重绘的变更在*同一*代次下修补切片，
        // 渲染器保持缓冲池其余部分不变。
        //
        //
        // 单帧可能重建两次（先事件处理，后 `tick`），第二次 diff 仅知晓自*第一次*重建以来的变更。
        // 因此待处理切片会累积，直到宿主实际将其上传（`mark_uploaded`）；
        // 此处直接覆写会丢失帧动画 tick 之前做出的所有绘制变更。
        //
        //
        if self.external_diff {
            // 宿主运行时自行对帧做 diff；丢弃外壳原本为自身上传器累积的切片。
            //
            self.dirty_ranges.clear();
        } else {
            let diff = diff_scenes(&previous, scene);
            let bumps_generation = diff.bumps_generation();
            match diff {
                // 无任何变化：本帧早期重建仍待处理的切片必须保留。
                //
                SceneDiff::Identical => {}
                SceneDiff::Ranges(ranges) => merge_ranges(&mut self.dirty_ranges, ranges),
                // 形状已变化，因此代次必须推进，整个场景重新全量上传。
                //
                SceneDiff::Whole => {
                    self.dirty_ranges.clear();
                    self.generation = self.generation.wrapping_add(1);
                }
            }
            let stride = core::mem::size_of::<unbound_gpu::data::GpuPrimitiveInstance>() as u32;
            self.state.demo.upload_bytes = if bumps_generation {
                (scene.primitives.len() as u32).saturating_mul(stride)
            } else {
                self.dirty_ranges
                    .iter()
                    .map(|(start, end)| (end - start) * stride)
                    .sum()
            };
        }
        self.state.demo.primitive_count = scene_len;
        self.state.demo.draw_calls = draw_calls;
        self.regions = output.regions;
        self.focus_order = output.focus_order;
        self.focus_emits = output.focus_emits;
        self.ranges = output.ranges;
        self.scroll_zones = output.scroll_zones;
        self.semantics = output.semantics;
        self.text_arena = output.text_arena;
        self.text_spans = output.text_spans;
        self.clip_aabbs = output.clip_aabbs;
        self.node_spans = output.node_spans;
        self.emitted_widgets = output.emitted_widgets;
        self.layout = layout;
        self.page_layout = Some(page_layout);
        self.scrollbar = scrollbar;
        if self.state.active_page == PageId::Parity {
            let max_scroll = self
                .state
                .parity_inspector
                .list_scrollbar
                .get()
                .map_or(0.0, |bar| bar.max_scroll);
            self.state.parity_inspector.list_scroll = self
                .state
                .parity_inspector
                .list_scroll
                .clamp(0.0, max_scroll);
        }
        self.nav_layout = resolved_nav_layout;
        self.last_revision = self.state.revision;
        self.last_hover = hover;
        self.last_pressed = pressed;
        self.last_focus = focused;
        self.last_focus_visible = inter.focus_visible;
        self.last_viewport = viewport;
    }

    /// 推进时间驱动的演示、`NavigationView` 弹簧动效、3D 视口相机动效与顶栏 Tooltip 延迟计时器。
    pub fn tick(&mut self, dt: f32) -> bool {
        self.tick_with_flags(dt).0
    }

    /// 推进时间驱动的演示，返回 `(any_moving, needs_layout)` 以便 `reduce` 精确区分 `PAINT` 与 `LAYOUT` 脏标。
    pub(crate) fn tick_with_flags(&mut self, dt: f32) -> (bool, bool) {
        let nav_desc = build_navigation_view_desc(
            &self.state,
            self.layout.viewport,
            None,
            self.nav_view.is_pane_open,
        );
        let nav_moving = self
            .nav_view
            .tick_with_policy(dt, &nav_desc, self.content_motion_policy);
        let content_moving = self.content_host.tick(dt, self.content_motion_policy);
        let demo_moving = self.state.tick(dt);
        self.icon_motion_clock_secs += f64::from(dt.max(0.0));
        let im_policy = self.effective_icon_motion_policy();
        let im_outcome =
            self.icon_motions
                .step(dt.max(0.0), self.icon_motion_clock_secs, im_policy);
        self.sync_icon_motion_telemetry();
        let icon_motion_moving = im_outcome.repaint || im_outcome.has_continuous;
        let curtain_moving = self.state.active_page == PageId::Parity
            && self.state.parity_inspector.tick_curtain(dt);
        let custom_vp_moving = self.state.tick_custom_viewport(dt);
        let tooltip_hover = if !self.state.search.focused
            && !self.state.lang_dropdown_open
            && !self.state.zoom_dropdown_open
            && !self.editor_menu_open()
        {
            tooltip_target_of(
                &self.state,
                &self.updater,
                &self.layout,
                &self.nav_layout,
                self.page_layout.as_ref(),
                self.window_maximized,
                &mut self.labels,
                self.last_hover,
            )
            .and(self.last_hover)
        } else {
            None
        };
        let tooltip_desc = unbound_widgets::tooltip::TooltipDesc::new(
            Rect::ZERO,
            self.layout.viewport,
            Vec2::ZERO,
        );
        let tooltip_changed =
            self.tooltip
                .update(&tooltip_desc, tooltip_hover, (dt * 1000.0).max(0.0));
        if tooltip_changed {
            self.state.bump();
        }
        let tooltip_pending = self.tooltip.delay().is_some() && !self.tooltip.visible();
        let menu_hover_popover_changed = if self.menu.is_open() {
            let now_ms = self.clock_ms();
            self.editor_menu_hover_popover.tick(now_ms)
        } else {
            false
        };
        if menu_hover_popover_changed {
            self.state.bump();
        }
        let menu_hover_popover_pending =
            self.menu.is_open() && self.editor_menu_hover_popover.close_deadline_ms.is_some();
        if !self.is_tab_view_active() {
            self.state.sandbox.tab_hover_preview_enabled.set(false);
            self.state.sandbox.tab_hover_preview_card_node.set(None);
            self.state
                .sandbox
                .tab_hover_preview_capture_target
                .set(None);
            self.state.sandbox.tab_hover_preview_hovered_key.set(None);
            self.state
                .sandbox
                .tab_hover_preview_media
                .set(unbound_widgets::TabPreviewMedia::MetadataFallback);
            self.state
                .sandbox
                .tab_hover_preview_targets
                .borrow_mut()
                .clear();
        }
        let tab_preview_transition = if self.state.sandbox.tab_hover_preview_enabled.get() {
            let targets = self.state.sandbox.tab_hover_preview_targets.borrow();
            if targets.is_empty() {
                self.state.sandbox.tab_hover_preview.borrow_mut().dismiss();
                unbound_widgets::HoverPreviewTransition::default()
            } else {
                let pointer_over_card = self
                    .state
                    .sandbox
                    .tab_hover_preview_card_node
                    .get()
                    .is_some_and(|card_node| self.last_hover == Some(card_node));
                self.state.sandbox.tab_hover_preview.borrow_mut().step(
                    unbound_widgets::HoverPreviewStepInput::new(
                        self.last_hover,
                        &targets,
                        (dt * 1000.0).max(0.0),
                    )
                    .with_pointer_over_card(pointer_over_card),
                )
            }
        } else {
            self.state
                .sandbox
                .tab_hover_preview
                .borrow_mut()
                .dismiss_and_clear_warmup();
            unbound_widgets::HoverPreviewTransition::default()
        };
        if tab_preview_transition.needs_repaint() {
            self.state.bump();
        }
        let layout_moving = nav_moving
            || demo_moving
            || curtain_moving
            || tooltip_changed
            || menu_hover_popover_changed
            || tab_preview_transition.needs_repaint();
        if nav_moving
            || content_moving
            || demo_moving
            || curtain_moving
            || custom_vp_moving
            || icon_motion_moving
        {
            self.state.bump();
        }
        let any_moving = layout_moving
            || content_moving
            || tooltip_pending
            || menu_hover_popover_pending
            || tab_preview_transition.needs_tick
            || custom_vp_moving
            || icon_motion_moving;
        (any_moving, layout_moving)
    }

    /// 当前是否正处于 `TabView` 组件详情页。
    #[must_use]
    pub fn is_tab_view_active(&self) -> bool {
        self.state.active_page == PageId::Components
            && self.state.active_component == Some(WidgetCatalogId::TabView)
    }

    /// 同步 `TabView` 演示页的托管实时悬停预览目标与 L1 热快照媒体（ADR-0133）。
    ///
    /// 由宿主渲染前钩子调用，将 `navigation.rs` 声明的活跃内容区 ROI 下发给 `AppRuntime`，
    /// 并实时解析当前悬停标签对应的 L1 托管热快照（缺失或 `Pending` 时平滑退化 L3）。
    pub fn sync_tab_hover_preview_with_runtime(
        runtime: &mut unbound_app::AppRuntime<crate::runtime_app::ShowcaseWindowApp>,
    ) -> unbound_app::DirtyFlags {
        let (target, hovered_key, prev_media) = match runtime.application() {
            crate::runtime_app::ShowcaseWindowApp::Gallery(app) if app.is_tab_view_active() => {
                let hovered_key = if app.state.sandbox.tab_hover_preview_enabled.get() {
                    app.state
                        .sandbox
                        .tab_hover_preview
                        .borrow()
                        .active_tab()
                        .and_then(|(_, tab_id)| {
                            app.state
                                .sandbox
                                .tab_view_tabs
                                .get(tab_id as usize)
                                .map(|title| {
                                    crate::pages::components::navigation::tab_hover_preview_cache_key(
                                        title.as_str(),
                                    )
                                })
                        })
                } else {
                    None
                };
                let target = app
                    .state
                    .sandbox
                    .tab_hover_preview_capture_target
                    .get()
                    .map(|mut t| {
                        t.hovering_active_tab = hovered_key == Some(t.active_key);
                        t
                    });
                (
                    target,
                    hovered_key,
                    app.state.sandbox.tab_hover_preview_media.get(),
                )
            }
            _ => {
                runtime.set_active_preview_capture_target(None);
                return unbound_app::DirtyFlags::NONE;
            }
        };
        runtime.set_active_preview_capture_target(target);
        let next_media = if let Some(key) = hovered_key {
            let resolved = runtime.resolve_preview_source(key, None);
            unbound_app::resolve_tab_preview_media(resolved, runtime.asset_hub())
        } else {
            unbound_widgets::TabPreviewMedia::MetadataFallback
        };
        if let crate::runtime_app::ShowcaseWindowApp::Gallery(app) = runtime.application_mut() {
            app.state
                .sandbox
                .tab_hover_preview_hovered_key
                .set(hovered_key);
            app.state.sandbox.tab_hover_preview_media.set(next_media);
            if next_media != prev_media {
                app.state.bump();
                return unbound_app::DirtyFlags::PAINT;
            }
        }
        unbound_app::DirtyFlags::NONE
    }

    /// 当前是否正处于 `CustomViewport` 组件详情页。
    #[must_use]
    pub fn is_custom_viewport_active(&self) -> bool {
        self.state.active_page == PageId::Components
            && self.state.active_component == Some(WidgetCatalogId::CustomViewport)
    }

    /// 判断给定坐标是否命中当前活跃的 `CustomViewport` 区域。
    #[must_use]
    pub fn is_custom_viewport_hit(&self, position: Vec2) -> bool {
        self.is_custom_viewport_active()
            && self
                .state
                .custom_viewport
                .last_viewport_rect
                .get()
                .is_some_and(|rect| rect.contains_point(position))
    }

    /// 根据最新悬停节点同步壳层 Tooltip 延迟状态机与 `TimerQueue` 单次唤醒定时器（ADR-0035）。
    pub fn sync_tooltip_hover(&mut self, hovered: Option<u64>, ctx: &mut unbound_app::AppContext) {
        let tooltip_hover = if !self.state.search.focused
            && !self.state.lang_dropdown_open
            && !self.state.zoom_dropdown_open
            && !self.editor_menu_open()
        {
            tooltip_target_of(
                &self.state,
                &self.updater,
                &self.layout,
                &self.nav_layout,
                self.page_layout.as_ref(),
                self.window_maximized,
                &mut self.labels,
                hovered,
            )
            .and(hovered)
        } else {
            None
        };
        let tooltip_desc = unbound_widgets::tooltip::TooltipDesc::new(
            Rect::ZERO,
            self.layout.viewport,
            Vec2::ZERO,
        );
        if self.tooltip.update(&tooltip_desc, tooltip_hover, 0.0) {
            self.state.bump();
        }
        self.sync_tooltip_timer(ctx);
    }

    /// 同步当前 Tooltip 延迟状态与 `AppContext` 一次性定时器。
    pub fn sync_tooltip_timer(&mut self, ctx: &mut unbound_app::AppContext) {
        let pending = self
            .tooltip
            .remaining_delay_ms()
            .filter(|ms| *ms > 0.0)
            .zip(self.tooltip.hovered_anchor());
        match pending {
            Some((remaining_ms, anchor)) => {
                if self.tooltip_timer_anchor != Some(anchor) || self.tooltip_timer.is_none() {
                    if let Some(old) = self.tooltip_timer.take() {
                        ctx.cancel_timer(old);
                    }
                    let delay =
                        std::time::Duration::from_millis(remaining_ms.ceil().max(1.0) as u64);
                    let token =
                        ctx.set_timeout(delay, |token| unbound_app::AppEvent::Timer { token });
                    self.tooltip_timer = Some(token);
                    self.tooltip_timer_anchor = Some(anchor);
                }
            }
            None => {
                if let Some(old) = self.tooltip_timer.take() {
                    ctx.cancel_timer(old);
                }
                self.tooltip_timer_anchor = None;
            }
        }
    }

    /// 处理到期的一次性 Tooltip 延迟定时器并立即点亮气泡。
    pub fn handle_tooltip_timer(&mut self, token: unbound_app::TimerToken) -> bool {
        if self.tooltip_timer != Some(token) {
            return false;
        }
        self.tooltip_timer = None;
        self.tooltip_timer_anchor = None;
        let remaining_ms = self.tooltip.remaining_delay_ms().unwrap_or(0.0);
        let anchor = self.tooltip.hovered_anchor();
        let tooltip_desc = unbound_widgets::tooltip::TooltipDesc::new(
            Rect::ZERO,
            self.layout.viewport,
            Vec2::ZERO,
        );
        if self
            .tooltip
            .update(&tooltip_desc, anchor, remaining_ms + 1.0)
        {
            self.state.bump();
        }
        true
    }

    /// 移动指针（逻辑像素）。
    ///
    /// 仅外壳正在运行的拖拽会跟随指针；悬停本身由运行时负责，此处无需路由。
    ///
    pub fn pointer_move(&mut self, position: Vec2) {
        self.pointer = position;
        if self.menu.is_open() {
            let now_ms = self.clock_ms();
            if self
                .editor_menu_hover_popover
                .update_pointer(position, now_ms)
                || self.editor_menu_hover_popover.tick(now_ms)
            {
                self.state.bump();
            }
        }
        if self.state.search.open {
            let hovered_index = self.last_hover.and_then(decode_search_row_node);
            let desc = self.search_box_desc();
            let outcome = reduce_search_box(
                &desc,
                &mut self.state.search.inner,
                &SearchBoxEvent::PointerMove {
                    pos: position,
                    hovered_index,
                },
            );
            if outcome.handled {
                self.state.bump();
            }
        }
        if self.state.active_page == PageId::Parity
            && self.parity_list_scroll_drag.is_none()
            && self.state.parity_inspector.scrub_curtain(position)
        {
            self.state.bump();
        }
        if self.state.active_page == PageId::Components {
            match self.state.active_component {
                Some(WidgetCatalogId::CalendarView) => {
                    if let Some(rect) = self.state.sandbox.calendar_stage_rect.get() {
                        let desc = unbound_widgets::DatePickerDesc::new(rect);
                        if self
                            .state
                            .sandbox
                            .calendar_view
                            .handle_hover(&desc, position)
                        {
                            self.state.bump();
                        }
                    }
                }
                Some(WidgetCatalogId::DateRangePicker) => {
                    if let Some(rect) = self.state.sandbox.date_range_stage_rect.get() {
                        let desc = unbound_widgets::DatePickerDesc::new(rect);
                        if self
                            .state
                            .sandbox
                            .date_range_picker
                            .handle_hover(&desc, position)
                        {
                            self.state.bump();
                        }
                    }
                }
                _ => {}
            }
        }
        let nav_desc = build_navigation_view_desc(
            &self.state,
            self.layout.viewport,
            None,
            self.nav_view.is_pane_open,
        );
        if self.nav_view.scrollbar_drag.is_some() {
            let now_ms = self.clock_ms();
            if self
                .nav_view
                .handle_pointer_drag(&nav_desc, &self.nav_layout, position, now_ms)
            {
                self.state.bump();
            }
        } else {
            let active_pane_rect = self
                .nav_layout
                .overlay_rect
                .unwrap_or(self.nav_layout.pane_rect);
            let pane_changed = self
                .nav_view
                .set_pane_hovered(active_pane_rect.contains_point(position));
            let bar_hovered = nav_desc
                .menu_scrollbar_desc(&self.nav_layout, &self.nav_view, false)
                .is_some_and(|bar| bar.is_visible() && bar.track_rect().contains_point(position));
            let bar_changed = self.nav_view.set_scrollbar_hovered(bar_hovered);
            if pane_changed || bar_changed {
                self.state.bump();
            }
        }
        if let Some(grab) = self.scroll_drag {
            if let Some(bar) = self.scrollbar {
                let scroll = bar.scroll_for(position.y - grab);
                if (scroll - self.state.content_scroll).abs() > 0.01 {
                    self.state.content_scroll = scroll;
                    self.state.bump();
                }
            }
        }
        if let Some((card, grab)) = self.list_scroll_drag {
            if let Some(bar) = self.list_scrollbar(card) {
                let scroll = bar.scroll_for(position.y - grab);
                if (scroll - self.state.demo.list_scroll[card]).abs() > 0.01 {
                    self.state.demo.list_scroll[card] = scroll;
                    self.state.bump();
                }
            }
        }
        if let Some(grab) = self.parity_list_scroll_drag {
            if self.state.active_page == PageId::Parity {
                if let Some(bar) = self.state.parity_inspector.list_scrollbar.get() {
                    let scroll = bar.scroll_for(position.y - grab);
                    if (scroll - self.state.parity_inspector.list_scroll).abs() > 0.01 {
                        self.state.parity_inspector.list_scroll = scroll;
                        self.state.bump();
                    }
                }
            }
        }
        if let Some((id, card, grab)) = self.sandbox_scroll_drag {
            if self.state.active_page == PageId::Components {
                self.update_sandbox_scrollbar_drag(id, card, position.y, grab);
            }
        }
        if let Some((id, node)) = self.drag_editor {
            if let Some(bounds) = self.region_bounds(node) {
                let local_x = position.x - bounds.origin.x - Self::editor_padding(id);
                let offset = {
                    let edit = self.editor_edit(id).clone();
                    crate::editor::pointer_offset(
                        &mut self.labels,
                        &edit,
                        Self::editor_font_size(id),
                        local_x,
                    )
                };
                let _ = self.editor_event(
                    id,
                    unbound_widgets::text_input::TextInputEvent::PointerDrag { offset },
                );
            }
        }
        // 拖拽仅在外壳于按压时启动后才存在，因此无需查询快照：
        // `Option` *本身*就代表捕获状态。
        //
        if let Some(node) = self.dragging_range {
            self.update_range(node, position);
        }
        if self.panning.is_some() {
            let zoom = self.state.demo.canvas_zoom.max(0.01);
            let delta = position - self.panning.unwrap_or(position);
            self.state.demo.canvas_pan -= delta / zoom;
            self.panning = Some(position);
            self.state.bump();
        }
        if let Some((start, _)) = self.state.demo.marquee {
            self.state.demo.marquee = Some((start, position));
            self.state.bump();
        }
        if self.state.demo.drag_active.is_some() {
            self.state.demo.drag_position = Some(position);
            self.state.bump();
        }
        if self.state.demo.panel_stack.stack.drag.is_pending()
            || self.state.demo.panel_stack.stack.drag.is_dragging()
        {
            let rects = self.state.demo.panel_stack.panel_rects.borrow().clone();
            let now_ms = self.clock_ms();
            let _ = self
                .state
                .demo
                .panel_stack
                .stack
                .update_header_drag_at(position, &rects, now_ms);
            if self.state.demo.panel_stack.stack.drag.is_dragging() {
                self.state.demo.panel_stack.last_action =
                    "Reordering panel (Esc to cancel)".to_owned();
            }
            self.state.bump();
        }
        if self.state.demo.curve_editor.active().is_some() {
            if let Some(rect) = demo_rect(self, PageId::Springs, 1, 1) {
                let point = CurveEditorDesc::new(rect).from_screen(position);
                if self.state.demo.curve_editor.drag_to(point) {
                    self.state.bump();
                }
            }
        }
        if self.state.demo.resizable_popups.session.is_dragging() {
            let rp = &mut self.state.demo.resizable_popups;
            if let Some(preview) = rp.session.drag_to_preview(position) {
                if let Some(drag) = rp.session.active() {
                    rp.last_feedback = format!(
                        "Preview {:?} -> {:.0}x{:.0} dp",
                        drag.handle, preview.x, preview.y
                    );
                }
                self.state.bump();
            }
        }
    }

    /// 按下指针。
    ///
    /// 仅*捕获*指针的控件在此响应：滚动条、滑块与可拖拽演示舞台。
    /// 所有离散控件均等待释放，因此按下后拖离控件绝不会激活它。
    ///
    /// 只有左键承担聚焦与拖拽捕获；右键与中键仅执行关闭浮层、失焦等公共逻辑，
    /// 编辑器聚焦与插入符定位交给随后的上下文菜单事件。
    ///
    pub fn pointer_down(&mut self, position: Vec2, target: Option<u64>, button: PointerButton) {
        self.pointer = position;
        self.tooltip.hide();
        // 点击 FPS 输入框之外的任意位置会提交待定值，就像原生微调框在失焦时一样。
        //
        if self.state.fps_input.focused && target != Some(target::id(Target::FpsInput)) {
            self.state.commit_fps_input();
        }
        // 点击编辑器上下文菜单之外的区域会关闭菜单，并吞掉这次点击。
        //
        if self.menu.is_open()
            && !matches!(
                target.and_then(target::decode),
                Some(Target::EditorMenuItem(_))
            )
        {
            let inside_footer_or_popover = self.editor_menu_desc().is_some_and(|desc| {
                desc.footer_rect()
                    .is_some_and(|r| r.contains_point(position))
                    || desc
                        .footer_keyboard_rect()
                        .is_some_and(|r| r.contains_point(position))
            }) || (self.editor_menu_hover_popover.open
                && self.editor_menu_hover_popover.contains_point(position));
            if inside_footer_or_popover {
                return;
            }
            self.close_editor_menu(unbound_widgets::context_menu::ContextClose::ClickOutside);
            return;
        }
        // 当 NavigationView 处于 Overlay 浮层或子菜单 Flyout 打开态时，点击外部区域自动轻闭。
        let nav_desc = build_navigation_view_desc(
            &self.state,
            self.layout.viewport,
            None,
            self.nav_view.is_pane_open,
        );
        if self.nav_view.has_open_transient_surface(&nav_desc) {
            let inside_overlay = self
                .nav_layout
                .overlay_rect
                .is_some_and(|r| r.contains_point(position));
            let inside_flyout = self
                .nav_layout
                .flyout_rect
                .is_some_and(|r| r.contains_point(position));
            let inside_switcher = sidebar_switcher_bar_rect(
                self.layout.top_bar,
                &self.nav_layout,
                self.nav_view.is_pane_open,
                self.state.active_page,
            )
            .is_some_and(|r| r.contains_point(position));
            let on_toggle = target == Some(target::id(Target::NavToggle));
            if !inside_overlay && !inside_flyout && !inside_switcher && !on_toggle {
                if self.nav_view.open_flyout_parent_id.is_some() {
                    self.nav_view.open_flyout_parent_id = None;
                    self.state.bump();
                } else if self.nav_view.is_overlay_open(&nav_desc) {
                    self.nav_view.set_pane_open(false, &nav_desc);
                    self.drain_navigation_view_events();
                    self.state.bump();
                }
            }
        }
        // 点击标题栏语言或缩放下拉菜单之外的区域时自动收起浮层。
        if (self.state.lang_dropdown_open || self.state.zoom_dropdown_open)
            && !matches!(
                target.and_then(target::decode),
                Some(Target::LangMenu | Target::Lang(_) | Target::ZoomMenu | Target::Zoom(_))
            )
        {
            self.state.lang_dropdown_open = false;
            self.state.zoom_dropdown_open = false;
            self.state.bump();
        }
        // 点击文本渲染页字体族或字重下拉菜单之外的区域时自动收起浮层。
        if self.state.text_render.family_dropdown_open
            || self.state.text_render.weight_dropdown_open
        {
            let keep_open = matches!(
                target.and_then(target::decode),
                Some(Target::Demo(page, 0, part))
                    if page == PageId::TextRender.index() as u8
                        && (part == pages::text_render::FONT_FAMILY_TRIGGER_PART
                            || part == pages::text_render::FONT_WEIGHT_TRIGGER_PART
                            || (pages::text_render::FONT_FAMILY_PART_BASE
                                ..pages::text_render::FONT_FAMILY_PART_BASE
                                    + pages::text_render::FONT_FAMILY_OPTIONS.len() as u16)
                                .contains(&part)
                            || (pages::text_render::FONT_WEIGHT_PART_BASE
                                ..pages::text_render::FONT_WEIGHT_PART_BASE
                                    + pages::text_render::FONT_WEIGHT_OPTIONS.len() as u16)
                                .contains(&part))
            );
            if !keep_open {
                self.state.text_render.family_dropdown_open = false;
                self.state.text_render.weight_dropdown_open = false;
                self.state.bump();
            }
        }
        // 点击编辑器之外的区域时释放编辑器焦点：选区随焦点一起折叠，
        // 否则旧选区会在后续悬停时继续显示。上下文菜单项属于编辑器本身。
        let is_search_node = target.is_some_and(is_search_sub_node);
        let editor_related = is_search_node
            || target.and_then(target::decode).is_some_and(|item| {
                Self::editor_for_target(item).is_some()
                    || matches!(
                        item,
                        Target::EditorMenuItem(_)
                            | Target::SearchResult(_)
                            | Target::SearchComponent(_)
                            | Target::Demo(_, _, _)
                    )
            });
        let had_focused_editor =
            self.focused_editor().is_some() || self.state.sandbox.active_text_widget.is_some();
        if self.state.search.open && !editor_related {
            let now_ms = self.clock_ms();
            let desc = self.search_box_desc();
            let _ = reduce_search_box(
                &desc,
                &mut self.state.search.inner,
                &SearchBoxEvent::OutsideDismiss { now_ms },
            );
            self.state.bump();
        }
        if had_focused_editor && !editor_related {
            self.state.blur_editors();
            self.state.bump();
        }
        // 右键与中键不聚焦、不进入拖拽：右键的编辑器定位由上下文菜单事件完成，
        // 若在此处走 `begin_press_target`，选区会在菜单打开前就被折叠。
        if button == PointerButton::Left {
            if let Some(node) = target {
                if node == NAV_SCROLLBAR_THUMB_NODE || node == NAV_SCROLLBAR_TRACK_NODE {
                    let now_ms = self.clock_ms();
                    if self.nav_view.handle_pointer_down(
                        &nav_desc,
                        &self.nav_layout,
                        position,
                        now_ms,
                    ) {
                        self.state.bump();
                    }
                    return;
                }
                self.pending_focus = Some(node);
                if let Some(target) = target::decode(node) {
                    self.begin_press_target(target, position);
                }
            }
        }
    }

    /// 释放指针。
    ///
    /// 释放本身从不激活控件：仅当按压落在同一控件上且从未转为拖拽时，
    /// 运行时才单独上报 [`AppEvent::Click`](unbound_app::AppEvent::Click)。
    ///
    pub fn pointer_up(&mut self, position: Vec2) {
        self.pointer = position;
        if self.nav_view.handle_pointer_up(position) {
            self.state.bump();
        }
        if let Some((id, _)) = self.drag_editor.take() {
            let _ = self.editor_event(id, unbound_widgets::text_input::TextInputEvent::PointerUp);
        }
        self.finish_drag(position);
        self.sandbox_scroll_drag = None;
        self.dragging_range = None;
        self.panning = None;
        if self.state.demo.curve_editor.active().is_some() {
            self.state.demo.curve_editor.end();
            self.state.bump();
        }
        if self.state.demo.resizable_popups.session.is_dragging() {
            let rp = &mut self.state.demo.resizable_popups;
            if let Some(commit) = rp.session.commit_drag(&mut rp.store) {
                let (kind_label, default_size) =
                    if commit.popup_key == pages::layout::RESIZABLE_MODAL_KEY {
                        ("StandardModal", pages::layout::RESIZABLE_MODAL_DEFAULT_SIZE)
                    } else {
                        ("Flyout", pages::layout::RESIZABLE_FLYOUT_DEFAULT_SIZE)
                    };
                let resolved = commit.committed_size.resolve_with_fallback(default_size);
                rp.last_feedback = format!(
                    "Committed {kind_label} {:.0}x{:.0} dp{}",
                    resolved.x,
                    resolved.y,
                    if commit.marked_persistent_dirty {
                        " (persistent dirty)"
                    } else {
                        ""
                    }
                );
                self.state.bump();
            }
        }
    }

    /// 中止所有进行中的交互。
    ///
    /// 窗口失去焦点：必须清除指针捕获、滚动条抓取与演示拖拽，
    /// 否则外壳会一直保留幽灵拖拽，直到用户恰好点击别处。
    ///
    pub fn cancel_interactions(&mut self) {
        self.tooltip.hide();
        if self.nav_view.handle_pointer_up(self.pointer) {
            self.state.bump();
        }
        self.scroll_drag = None;
        self.list_scroll_drag = None;
        self.parity_list_scroll_drag = None;
        self.sandbox_scroll_drag = None;
        self.dragging_range = None;
        self.panning = None;
        self.shift_held = false;
        // 编辑器拖拽也必须释放：否则失焦后仍会跟随指针拖动选区。
        self.drag_editor = None;
        // 失焦时折叠编辑器选区并丢弃未提交的输入法组合。
        self.state.blur_editors();
        // 两个拖拽都必须被清除，而非仅第一个：`||` 会短路并使第二个拖拽保持存活。
        //
        let marquee = self.state.demo.marquee.take();
        let drag = self.state.demo.drag_active.take();
        if marquee.is_some() || drag.is_some() {
            self.state.demo.drag_position = None;
            self.state.bump();
        }
        if self.state.demo.curve_editor.active().is_some() {
            self.state.demo.curve_editor.end();
            self.state.bump();
        }
        if self
            .state
            .demo
            .resizable_popups
            .session
            .cancel_drag()
            .is_some()
        {
            self.state.demo.resizable_popups.last_feedback =
                "Resize cancelled (preview discarded)".to_owned();
            self.state.bump();
        }
    }

    /// 外壳上的滚轮事件。
    pub fn wheel(&mut self, delta_y: f32) {
        self.tooltip.hide();
        // 菜单打开时滚轮只负责关闭菜单：不滚动其下方的页面，也不进入任何拖拽。
        if self.menu.is_open() {
            self.close_editor_menu(unbound_widgets::context_menu::ContextClose::Scroll);
            return;
        }
        let point = self.pointer;
        if self.state.search.open {
            if let Some(bounds) = self.search_overlay_bounds {
                if bounds.contains_point(point) {
                    let desc = self.search_box_desc();
                    let total = self.state.search.inner.resolve_items(&desc).len();
                    let total_h = total as f32 * desc.row_height.max(1.0);
                    let list_h = (bounds.height() - SEARCH_BOX_POPUP_PADDING * 2.0)
                        .max(desc.row_height.max(1.0));
                    let max_scroll = (total_h - list_h).max(0.0);
                    let next =
                        (self.state.search.scroll_offset_y - delta_y * 36.0).clamp(0.0, max_scroll);
                    if (next - self.state.search.scroll_offset_y).abs() > 0.01 {
                        self.state.search.scroll_offset_y = next;
                        self.state.bump();
                    }
                    return;
                }
            }
        }
        let active_nav_rect = self
            .nav_layout
            .overlay_rect
            .unwrap_or(self.nav_layout.pane_rect);
        if active_nav_rect.contains_point(point) {
            if self.nav_view.scroll_by(-delta_y * 44.0) {
                self.state.bump();
            }
            return;
        }
        if !self.layout.content.contains_point(point) {
            return;
        }
        if self.state.active_page == PageId::Components {
            match self.state.active_component {
                Some(WidgetCatalogId::CalendarView) => {
                    if let Some(rect) = self.state.sandbox.calendar_stage_rect.get() {
                        if rect.contains_point(point) {
                            if self.state.sandbox.calendar_view.handle_wheel(delta_y) {
                                self.state.bump();
                            }
                            return;
                        }
                    }
                }
                Some(WidgetCatalogId::DateRangePicker) => {
                    if let Some(rect) = self.state.sandbox.date_range_stage_rect.get() {
                        if rect.contains_point(point) {
                            if self.state.sandbox.date_range_picker.handle_wheel(delta_y) {
                                self.state.bump();
                            }
                            return;
                        }
                    }
                }
                Some(WidgetCatalogId::CalendarDatePicker) => {
                    if self.state.sandbox.calendar_date_picker.open
                        && self
                            .state
                            .sandbox
                            .calendar_date_picker
                            .calendar
                            .handle_wheel(delta_y)
                    {
                        self.state.bump();
                        return;
                    }
                }
                Some(id @ (WidgetCatalogId::ScrollView | WidgetCatalogId::ScrollViewer)) => {
                    if let Some(rect) = self.state.sandbox.stage_rect(id) {
                        if rect.contains_point(point) && self.wheel_sandbox_scrollbar(id, delta_y) {
                            return;
                        }
                    }
                }
                _ => {}
            }
        }
        if self.state.active_page == PageId::Parity {
            if let Some(pane) = self.state.parity_inspector.list_pane_rect.get() {
                if pane.contains_point(point) {
                    let count = self.state.demo.parity_report.as_ref().map_or(0, |r| {
                        pages::parity_report::filtered_case_indices(
                            r,
                            &self.state.parity_inspector,
                            self.state.search.text(),
                        )
                        .len()
                    });
                    let max_scroll = pages::parity_report::list_max_scroll(pane, count);
                    let next = (self.state.parity_inspector.list_scroll - delta_y * 44.0)
                        .clamp(0.0, max_scroll);
                    if (next - self.state.parity_inspector.list_scroll).abs() > 0.01 {
                        self.state.parity_inspector.list_scroll = next;
                        self.state.bump();
                    }
                    return;
                }
            }
        }
        if let Some((zone_rect, tag)) = self
            .scroll_zones
            .iter()
            .find(|(rect, _)| rect.contains_point(point))
        {
            let zone_rect = *zone_rect;
            let tag = *tag;
            match tag {
                // 标签 1 为第一张列表卡片，标签 5 为第二张；各自拥有独立的偏移与行度量。
                // 区域即视口，因此其高度就是精确的钳制边界（不含表头）。
                //
                1 | 5 => {
                    let card = if tag == 1 { 0 } else { 1 };
                    let row = self.list_row_height(card);
                    let total = self.list_total(card);
                    let stage_h = zone_rect.size.y;
                    let scroll = self.state.demo.list_scroll[card];
                    self.state.demo.list_scroll[card] = (scroll - delta_y * row * 2.0)
                        .clamp(0.0, (total as f32 * row - stage_h).max(0.0));
                    self.state.bump();
                }
                2 => {
                    let factor = (1.0 + delta_y * 0.08).clamp(0.85, 1.2);
                    self.state.demo.canvas_zoom =
                        (self.state.demo.canvas_zoom * factor).clamp(0.4, 2.5);
                    self.state.bump();
                }
                3 | 4 => {}
                _ => {}
            }
            return;
        }
        let max = self
            .page_layout
            .as_ref()
            .map_or(0.0, |page| content_max_scroll(&self.layout, page));
        let next = (self.state.content_scroll - delta_y * 52.0).clamp(0.0, max);
        if (next - self.state.content_scroll).abs() > 0.01 {
            self.state.content_scroll = next;
            self.state.bump();
        }
    }

    /// 文本控件是否持有键盘焦点。
    ///
    /// 窗口仅在此为 true 时启用 IME；若对整个应用常驻启用，会在每个页面上弹出候选条。
    ///
    #[must_use]
    pub fn ime_active(&self) -> bool {
        self.focused_editor().is_some() || self.state.sandbox.active_text_widget.is_some()
    }

    /// 候选框应锚定的位置（逻辑像素），由绘制阶段按插入符位置更新。
    #[must_use]
    pub fn ime_caret(&self) -> Vec2 {
        self.state.ime_anchor()
    }

    /// 将已提交的文本插入当前聚焦控件。
    ///
    /// 控制字符会被丢弃：文本框为单行，提交中混入的换行符会破坏缓冲区。
    ///
    pub fn type_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|c| !c.is_control()).collect();
        if filtered.is_empty() {
            return;
        }
        if let Some(id) = self.focused_editor() {
            self.editor_event(
                id,
                unbound_widgets::text_input::TextInputEvent::Insert(filtered),
            );
            return;
        }
        if let Some(wid) = self.state.sandbox.active_text_widget {
            if wid == WidgetCatalogId::TagInput {
                let desc = unbound_widgets::tag_input::TagInputDesc::new(Rect::ZERO);
                if self
                    .state
                    .sandbox
                    .tag_input
                    .on_text_input(
                        &desc,
                        &unbound_widgets::text_input::TextInputEvent::Insert(filtered),
                    )
                    .changed
                {
                    self.state.bump();
                }
                return;
            }
            if wid == WidgetCatalogId::HotkeyInput {
                return;
            }
            let filtered = if wid == WidgetCatalogId::PinInput {
                let digits: String = filtered.chars().filter(|c| c.is_ascii_digit()).collect();
                if digits.is_empty() {
                    return;
                }
                digits
            } else {
                filtered
            };
            let default = crate::state::ComponentSandboxState::default_text_for(wid);
            let max_bytes = if wid == WidgetCatalogId::PinInput {
                6
            } else if crate::state::ComponentSandboxState::is_multiline_widget(wid) {
                4096
            } else {
                256
            };
            let mut desc =
                unbound_widgets::text_input::TextInputDesc::new(Rect::new(0.0, 0.0, 1.0, 1.0));
            desc.max_bytes = max_bytes;
            let edit = self.state.sandbox.text_edit_mut(wid, default);
            let outcome = unbound_widgets::text_input::reduce_text_input(
                &desc,
                edit,
                &unbound_widgets::text_input::TextInputEvent::Insert(filtered),
            );
            if outcome.changed {
                self.state.bump();
            }
        }
    }

    /// 处理按住不放时 OS 重复发送的按键。
    ///
    /// 字符键与编辑键（含 Shift/Ctrl 修饰）随重复事件持续生效；
    /// 全选、复制、剪切、粘贴、撤销与重做是语义命令，只响应首次按下，
    /// 重复事件必须丢弃，否则长按会连续粘贴或连续撤销。
    pub fn key_repeat(&mut self, key: &PlatformKey, modifiers: Modifiers) {
        use unbound_widgets::text_input::TextInputEvent;

        let Some(id) = self.focused_editor() else {
            return;
        };
        let Some(event) = Self::key_to_edit_event(key, modifiers) else {
            return;
        };
        if matches!(
            event,
            TextInputEvent::SelectAll
                | TextInputEvent::Copy
                | TextInputEvent::Cut
                | TextInputEvent::Paste(_)
                | TextInputEvent::Undo
                | TextInputEvent::Redo
        ) {
            return;
        }
        let _ = self.editor_event(id, event);
    }

    /// 应用一次 IME 更新到当前聚焦控件。
    ///
    /// 组合文本直接写入编辑缓冲区；提交与取消都只作用于同一份真实文本，
    /// 因此同一次提交不会在页面上插入两次。
    pub fn apply_ime(&mut self, update: &unbound_app::ImeUpdate) {
        use unbound_widgets::text_input::TextInputEvent;

        if let Some(id) = self.focused_editor() {
            if update.cancelled {
                self.editor_event(id, TextInputEvent::ImeCancel);
                return;
            }
            if let Some(commit) = &update.commit {
                self.editor_event(
                    id,
                    TextInputEvent::ImeCommit {
                        text: commit.clone(),
                    },
                );
                return;
            }
            if update.enabled || !update.preedit.is_empty() {
                self.editor_event(
                    id,
                    TextInputEvent::ImePreedit {
                        text: update.preedit.clone(),
                        cursor: update.cursor_range.map(|(a, _)| a),
                    },
                );
            }
            return;
        }
        if let Some(wid) = self.state.sandbox.active_text_widget {
            let ev = if update.cancelled {
                Some(TextInputEvent::ImeCancel)
            } else if let Some(commit) = &update.commit {
                Some(TextInputEvent::ImeCommit {
                    text: commit.clone(),
                })
            } else if update.enabled || !update.preedit.is_empty() {
                Some(TextInputEvent::ImePreedit {
                    text: update.preedit.clone(),
                    cursor: update.cursor_range.map(|(a, _)| a),
                })
            } else {
                None
            };
            if let Some(ev) = ev {
                if wid == WidgetCatalogId::TagInput {
                    let desc = unbound_widgets::tag_input::TagInputDesc::new(Rect::ZERO);
                    if self
                        .state
                        .sandbox
                        .tag_input
                        .on_text_input(&desc, &ev)
                        .changed
                    {
                        self.state.bump();
                    }
                } else {
                    let default = crate::state::ComponentSandboxState::default_text_for(wid);
                    let mut desc = unbound_widgets::text_input::TextInputDesc::new(Rect::new(
                        0.0, 0.0, 1.0, 1.0,
                    ));
                    desc.max_bytes = 4096;
                    let edit = self.state.sandbox.text_edit_mut(wid, default);
                    let outcome = unbound_widgets::text_input::reduce_text_input(&desc, edit, &ev);
                    if outcome.changed {
                        self.state.bump();
                    }
                }
            }
        }
    }

    /// 把平台按键转换为编辑事件。
    fn key_to_edit_event(
        key: &PlatformKey,
        modifiers: Modifiers,
    ) -> Option<unbound_widgets::text_input::TextInputEvent> {
        use unbound_widgets::text_input::TextInputEvent;
        let extend = modifiers.shift;
        let event = match key {
            PlatformKey::Named(name) => match name.as_str() {
                "Backspace" if modifiers.control => TextInputEvent::DeleteWordBack,
                "Backspace" => TextInputEvent::Backspace,
                "Delete" if modifiers.control => TextInputEvent::DeleteWordForward,
                "Delete" => TextInputEvent::Delete,
                "ArrowLeft" if modifiers.control => TextInputEvent::MoveWordLeft { extend },
                "ArrowLeft" => TextInputEvent::MoveLeft { extend },
                "ArrowRight" if modifiers.control => TextInputEvent::MoveWordRight { extend },
                "ArrowRight" => TextInputEvent::MoveRight { extend },
                "ArrowUp" | "Home" => TextInputEvent::Home { extend },
                "ArrowDown" | "End" => TextInputEvent::End { extend },
                _ => return None,
            },
            PlatformKey::Character(text) if modifiers.control => {
                match text.to_ascii_lowercase().as_str() {
                    "a" => TextInputEvent::SelectAll,
                    "c" => TextInputEvent::Copy,
                    "x" => TextInputEvent::Cut,
                    "z" if modifiers.shift => TextInputEvent::Redo,
                    "z" => TextInputEvent::Undo,
                    "y" => TextInputEvent::Redo,
                    _ => return None,
                }
            }
            PlatformKey::Character(text) => {
                if text.is_empty() || text.chars().any(char::is_control) {
                    return None;
                }
                TextInputEvent::Insert(text.clone())
            }
            PlatformKey::Other(_) => return None,
        };
        Some(event)
    }

    /// 处理按键按下。
    /// `focused` 是运行时的聚焦节点：外壳本身不保存聚焦节点。
    /// `Tab` 绝不会到达此方法——运行时的 `FocusManager` 在派发前已步进焦点顺序。
    pub fn key(&mut self, key: &PlatformKey, modifiers: Modifiers, focused: Option<u64>) {
        use unbound_widgets::context_menu::ContextKey;
        self.tooltip.hide();

        if self.menu.is_open() {
            let context_key = match key {
                PlatformKey::Named(name) => match name.as_str() {
                    "ArrowUp" => Some(ContextKey::Up),
                    "ArrowDown" => Some(ContextKey::Down),
                    "ArrowLeft" => Some(ContextKey::Left),
                    "ArrowRight" => Some(ContextKey::Right),
                    "Enter" => Some(ContextKey::Enter),
                    "Escape" => Some(ContextKey::Escape),
                    _ => None,
                },
                _ => None,
            };
            if let Some(context_key) = context_key {
                if let Some(desc) = self.editor_menu_desc() {
                    if let Some(index) = self.menu.key(&desc, context_key) {
                        self.activate_editor_menu_item(index);
                    }
                }
                self.state.bump();
                return;
            }
            self.close_editor_menu(unbound_widgets::context_menu::ContextClose::ClickOutside);
        }

        if let Some(id) = self.focused_editor() {
            // Ctrl+V 需要宿主先读剪贴板，因此单独排队。
            if let PlatformKey::Character(text) = key {
                if modifiers.control && text.eq_ignore_ascii_case("v") {
                    self.pending_clipboard = Some(ClipboardRequest::Read);
                    return;
                }
            }
            if id == EditorId::Search {
                let sb_key = match key {
                    PlatformKey::Named(name) => match name.as_str() {
                        "ArrowDown" => Some(SearchBoxKey::ArrowDown),
                        "ArrowUp" => Some(SearchBoxKey::ArrowUp),
                        "PageDown" => Some(SearchBoxKey::PageDown),
                        "PageUp" => Some(SearchBoxKey::PageUp),
                        "Home" => Some(SearchBoxKey::Home),
                        "End" => Some(SearchBoxKey::End),
                        "Enter" => Some(SearchBoxKey::Enter),
                        "Escape" => Some(SearchBoxKey::Escape),
                        "Tab" => Some(SearchBoxKey::Tab),
                        "ArrowRight" => Some(SearchBoxKey::ArrowRight),
                        "Delete" => Some(SearchBoxKey::Delete),
                        _ => None,
                    },
                    PlatformKey::Character(text) => text.chars().next().map(SearchBoxKey::Char),
                    PlatformKey::Other(_) => None,
                };
                if let Some(sb_key) = sb_key {
                    let query_before = self.state.search.text().to_owned();
                    let desc = self.search_box_desc();
                    let outcome = reduce_search_box(
                        &desc,
                        &mut self.state.search.inner,
                        &SearchBoxEvent::Key {
                            key: sb_key,
                            ctrl: modifiers.control,
                            alt: modifiers.alt,
                            shift: modifiers.shift,
                        },
                    );
                    if let Some(submitted_id) = outcome.submitted.as_deref() {
                        self.activate_search_submission(submitted_id, &query_before);
                        return;
                    }
                    if let Some(deleted_id) = outcome.history_deleted.as_deref() {
                        self.state.search_history_targets.remove(deleted_id);
                    }
                    if outcome.escape_stage == Some(SearchBoxEscapeStage::Blurred) {
                        self.pending_blur = true;
                    }
                    if outcome.query_changed {
                        self.state.search.touch();
                        self.sync_editor_scroll(EditorId::Search);
                    }
                    if outcome.handled {
                        self.state.bump();
                        return;
                    }
                }
                if let Some(event) = Self::key_to_edit_event(key, modifiers) {
                    let _ = self.editor_event(EditorId::Search, event);
                }
                return;
            }
            match key {
                PlatformKey::Named(name) if name == "Escape" => {
                    // 组合进行中优先只取消组合：保留已提交的文本与焦点，
                    // 符合输入法“Esc 撤销本次组合”的惯例。
                    if self.editor_edit_mut(id).cancel_composition() {
                        self.editor_touch(id);
                        self.state.bump();
                        return;
                    }
                    if id == EditorId::Fps {
                        let limit = self.state.fps_limit;
                        self.editor_edit_mut(id).set_text(limit.to_string());
                    }
                    self.editor_blur(id);
                    self.state.bump();
                    return;
                }
                PlatformKey::Named(name) if name == "Enter" => {
                    match id {
                        EditorId::Fps => self.state.commit_fps_input(),
                        EditorId::Demo => {
                            self.editor_blur(id);
                            self.state.bump();
                        }
                        EditorId::Search => {}
                    }
                    return;
                }
                _ => {}
            }
            if let Some(event) = Self::key_to_edit_event(key, modifiers) {
                let _ = self.editor_event(id, event);
            }
            return;
        }
        if let Some(wid) = self.state.sandbox.active_text_widget {
            if let PlatformKey::Character(text) = key {
                if modifiers.control && text.eq_ignore_ascii_case("v") {
                    self.pending_clipboard = Some(ClipboardRequest::Read);
                    return;
                }
            }
            if wid == WidgetCatalogId::HotkeyInput {
                let key_label = match key {
                    PlatformKey::Named(n) if n == "Escape" => {
                        self.state.sandbox.blur_text_widget();
                        self.state.bump();
                        return;
                    }
                    PlatformKey::Named(n) => Some(n.clone()),
                    PlatformKey::Character(c) => Some(c.to_uppercase()),
                    PlatformKey::Other(_) => None,
                };
                if let Some(k) = key_label {
                    let mut parts = Vec::new();
                    if modifiers.control {
                        parts.push("Ctrl".to_owned());
                    }
                    if modifiers.alt {
                        parts.push("Alt".to_owned());
                    }
                    if modifiers.shift {
                        parts.push("Shift".to_owned());
                    }
                    parts.push(k);
                    self.state.sandbox.hotkey_text = parts.join("+");
                    self.state.bump();
                }
                return;
            }
            match key {
                PlatformKey::Named(name) if name == "Escape" => {
                    self.state.sandbox.blur_text_widget();
                    self.state.bump();
                    return;
                }
                PlatformKey::Named(name) if name == "Enter" => {
                    if wid == WidgetCatalogId::TagInput {
                        let desc = unbound_widgets::tag_input::TagInputDesc::new(Rect::ZERO);
                        if self.state.sandbox.tag_input.commit_input(&desc) {
                            self.state.bump();
                        }
                    } else if wid == WidgetCatalogId::AddressBar {
                        let raw = self
                            .state
                            .sandbox
                            .get_text(wid, "Workspace/Assets/Shaders")
                            .to_owned();
                        let segs: Vec<String> = raw
                            .split(['/', '\\'])
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                        if !segs.is_empty() {
                            self.state.sandbox.navigate_address_bar(segs);
                        }
                        self.state.sandbox.address_bar_editing = false;
                        self.state.sandbox.blur_text_widget();
                        self.state.bump();
                    } else if crate::state::ComponentSandboxState::is_multiline_widget(wid) {
                        let default = crate::state::ComponentSandboxState::default_text_for(wid);
                        let mut desc = unbound_widgets::text_input::TextInputDesc::new(Rect::new(
                            0.0, 0.0, 1.0, 1.0,
                        ));
                        desc.max_bytes = 4096;
                        let edit = self.state.sandbox.text_edit_mut(wid, default);
                        let outcome = unbound_widgets::text_input::reduce_text_input(
                            &desc,
                            edit,
                            &unbound_widgets::text_input::TextInputEvent::Insert("\n".to_owned()),
                        );
                        if outcome.changed {
                            self.state.bump();
                        }
                    } else {
                        self.state.sandbox.blur_text_widget();
                        self.state.bump();
                    }
                    return;
                }
                _ => {}
            }
            if let Some(event) = Self::key_to_edit_event(key, modifiers) {
                if wid == WidgetCatalogId::TagInput {
                    let desc = unbound_widgets::tag_input::TagInputDesc::new(Rect::ZERO);
                    if self
                        .state
                        .sandbox
                        .tag_input
                        .on_text_input(&desc, &event)
                        .changed
                    {
                        self.state.bump();
                    }
                } else {
                    let default = crate::state::ComponentSandboxState::default_text_for(wid);
                    let mut desc = unbound_widgets::text_input::TextInputDesc::new(Rect::new(
                        0.0, 0.0, 1.0, 1.0,
                    ));
                    desc.max_bytes = 4096;
                    let edit = self.state.sandbox.text_edit_mut(wid, default);
                    let outcome =
                        unbound_widgets::text_input::reduce_text_input(&desc, edit, &event);
                    if outcome.changed {
                        self.state.bump();
                    }
                    if let Some(copied) = outcome.copied.or(outcome.cut) {
                        self.pending_clipboard = Some(ClipboardRequest::Write(copied));
                    }
                    if outcome.paste_requested {
                        self.pending_clipboard = Some(ClipboardRequest::Read);
                    }
                }
            }
            return;
        }
        if matches!(key, PlatformKey::Named(name) if name == "Escape")
            && self.state.demo.panel_stack.stack.cancel_drag()
        {
            self.state.demo.panel_stack.last_action = "Drag cancelled (Esc, zero-dirty)".to_owned();
            self.state.bump();
            return;
        }
        if self.state.active_page == PageId::Components && !modifiers.control {
            let chord = match key {
                PlatformKey::Named(name) => match name.as_str() {
                    "ArrowLeft" => Some(unbound_input::KeyChord::new(
                        unbound_input::KeyName::Named("ArrowLeft"),
                    )),
                    "ArrowRight" => Some(unbound_input::KeyChord::new(
                        unbound_input::KeyName::Named("ArrowRight"),
                    )),
                    "ArrowUp" => Some(unbound_input::KeyChord::new(unbound_input::KeyName::Named(
                        "ArrowUp",
                    ))),
                    "ArrowDown" => Some(unbound_input::KeyChord::new(
                        unbound_input::KeyName::Named("ArrowDown"),
                    )),
                    "PageUp" => Some(unbound_input::KeyChord::new(unbound_input::KeyName::Named(
                        "PageUp",
                    ))),
                    "PageDown" => Some(unbound_input::KeyChord::new(
                        unbound_input::KeyName::Named("PageDown"),
                    )),
                    "Home" => Some(unbound_input::KeyChord::new(unbound_input::KeyName::Named(
                        "Home",
                    ))),
                    "End" => Some(unbound_input::KeyChord::new(unbound_input::KeyName::Named(
                        "End",
                    ))),
                    "Enter" => Some(unbound_input::KeyChord::new(unbound_input::KeyName::Named(
                        "Enter",
                    ))),
                    "Escape" => Some(unbound_input::KeyChord::new(unbound_input::KeyName::Named(
                        "Escape",
                    ))),
                    _ => None,
                },
                PlatformKey::Character(text) if text == " " => Some(unbound_input::KeyChord::new(
                    unbound_input::KeyName::Named("Space"),
                )),
                _ => None,
            };
            if let Some(chord) = chord {
                let handled = match self.state.active_component {
                    Some(WidgetCatalogId::CalendarView) => {
                        self.state.sandbox.calendar_view.handle_key(&chord)
                    }
                    Some(WidgetCatalogId::DateRangePicker) => {
                        self.state.sandbox.date_range_picker.handle_key(&chord)
                    }
                    _ => false,
                };
                if handled {
                    if self.state.active_component == Some(WidgetCatalogId::CalendarView) {
                        let dm = match self.state.sandbox.calendar_view.display_mode {
                            unbound_widgets::CalendarDisplayMode::Month => 0.0,
                            unbound_widgets::CalendarDisplayMode::Year => 1.0,
                            unbound_widgets::CalendarDisplayMode::Decade => 2.0,
                        };
                        let card =
                            pages::components::component_card_index(WidgetCatalogId::CalendarView);
                        self.state.set_knob(PageId::Components, card, 1, dm);
                    }
                    self.state.bump();
                    return;
                }
            }
        }
        if self.state.active_page == PageId::Parity && !modifiers.control {
            match key {
                PlatformKey::Named(name) if name == "ArrowDown" || name == "ArrowRight" => {
                    if let Some(report) = self.state.demo.parity_report.as_ref() {
                        if self.state.parity_inspector.step_selection(
                            report,
                            self.state.search.text(),
                            1,
                        ) {
                            self.state.bump();
                        }
                    }
                    return;
                }
                PlatformKey::Named(name) if name == "ArrowUp" || name == "ArrowLeft" => {
                    if let Some(report) = self.state.demo.parity_report.as_ref() {
                        if self.state.parity_inspector.step_selection(
                            report,
                            self.state.search.text(),
                            -1,
                        ) {
                            self.state.bump();
                        }
                    }
                    return;
                }
                PlatformKey::Character(ch) if ch == "1" => {
                    self.state.parity_inspector.view_mode =
                        pages::parity_report::ParityViewMode::SideBySide;
                    self.state.bump();
                    return;
                }
                PlatformKey::Character(ch) if ch == "2" => {
                    self.state.parity_inspector.view_mode =
                        pages::parity_report::ParityViewMode::Curtain;
                    self.state.bump();
                    return;
                }
                PlatformKey::Character(ch) if ch == "3" => {
                    self.state.parity_inspector.view_mode =
                        pages::parity_report::ParityViewMode::Overlay;
                    self.state.bump();
                    return;
                }
                PlatformKey::Character(ch)
                    if (ch == " " || ch.eq_ignore_ascii_case("l"))
                        && self.state.parity_inspector.view_mode
                            == pages::parity_report::ParityViewMode::Curtain =>
                {
                    self.state.parity_inspector.curtain_locked =
                        !self.state.parity_inspector.curtain_locked;
                    self.state.bump();
                    return;
                }
                _ => {}
            }
        }
        if modifiers.control {
            if let PlatformKey::Character(text) = key {
                if text.eq_ignore_ascii_case("k") {
                    self.focus_editor(EditorId::Search, target::id(Target::Search));
                }
            }
            return;
        }
        match key {
            PlatformKey::Named(name) if name == "Enter" => {
                if let Some(node) = focused {
                    if let Some(target) = target::decode(node) {
                        self.activate_target(target, self.pointer);
                    }
                }
            }
            PlatformKey::Character(text) if text == " " => {
                if let Some(node) = focused {
                    if let Some(target) = target::decode(node) {
                        self.activate_target(target, self.pointer);
                    }
                }
            }
            PlatformKey::Named(name) if name == "Escape" => {
                // 按官方浮层栈顺序逐层退栈（Tooltip 非阻断可共存，优先关闭最顶层瞬态浮层）。
                if self.state.lang_dropdown_open || self.state.zoom_dropdown_open {
                    self.state.lang_dropdown_open = false;
                    self.state.zoom_dropdown_open = false;
                    self.state.bump();
                } else if self.state.text_render.family_dropdown_open
                    || self.state.text_render.weight_dropdown_open
                {
                    self.state.text_render.family_dropdown_open = false;
                    self.state.text_render.weight_dropdown_open = false;
                    self.state.bump();
                } else if self.state.demo.dropdown_open {
                    self.state.demo.dropdown_open = false;
                    self.state.bump();
                } else if self.state.demo.modal_open {
                    self.state.demo.modal_open = false;
                    self.state.bump();
                } else {
                    let nav_desc = build_navigation_view_desc(
                        &self.state,
                        self.layout.viewport,
                        None,
                        self.nav_view.is_pane_open,
                    );
                    if self.nav_view.has_open_transient_surface(&nav_desc) {
                        self.nav_view.request_back(&nav_desc);
                        self.drain_navigation_view_events();
                    }
                    self.state.search.clear_query();
                    self.state.blur_editors();
                    self.state.bump();
                }
            }
            PlatformKey::Named(name) if name == "F12" => {
                self.state.show_hud = !self.state.show_hud;
                self.state.bump();
            }
            PlatformKey::Named(name)
                if matches!(
                    name.as_str(),
                    "ArrowDown" | "ArrowUp" | "PageDown" | "PageUp" | "Home" | "End"
                ) =>
            {
                self.scroll_page(name);
            }
            PlatformKey::Character(text) if text.eq_ignore_ascii_case("t") => {
                let next_pref =
                    pages::settings::current_theme_preference(&self.state).cycle_four_state();
                pages::settings::set_showcase_theme_preference(&mut self.state, next_pref);
                self.state.bump();
            }
            _ => {}
        }
    }

    /// 使用键盘滚动页面。
    ///
    /// 仅有滚轮是不够的：页面必须能在无指针时访问，`Home` / `End` 是跳转到顶部与底部的惯例方式。
    ///
    ///
    fn scroll_page(&mut self, key: &str) {
        let viewport = self.layout.content.size.y;
        let step = match key {
            "ArrowDown" => 40.0,
            "ArrowUp" => -40.0,
            "PageDown" => viewport * 0.8,
            "PageUp" => -viewport * 0.8,
            "Home" => f32::NEG_INFINITY,
            "End" => f32::INFINITY,
            _ => return,
        };
        let max = self
            .page_layout
            .as_ref()
            .map_or(0.0, |page| content_max_scroll(&self.layout, page));
        let next = if step.is_infinite() {
            if step > 0.0 { max } else { 0.0 }
        } else {
            (self.state.content_scroll + step).clamp(0.0, max)
        };
        if (next - self.state.content_scroll).abs() > 0.01 {
            self.state.content_scroll = next;
            self.state.bump();
        }
    }

    /// 激活点击落点处的控件。
    ///
    /// 仅当释放在被按压的控件上且按压从未转为拖拽时，运行时才上报点击，
    /// 因此这是唯一的激活入口。
    ///
    pub fn click(&mut self, node: u64, position: Vec2) {
        let hud_overlay_node = target::id(Target::HudOverlay);
        match self
            .state
            .perf
            .monitor_state
            .handle_action(hud_overlay_node, node)
        {
            unbound_widgets::PerformanceMonitorAction::None => {}
            unbound_widgets::PerformanceMonitorAction::CopySnapshot => {
                let summary = self.state.perf.snapshot().format_summary();
                self.pending_clipboard = Some(ClipboardRequest::Write(summary));
                self.state.bump();
                return;
            }
            _ => {
                self.state.bump();
                return;
            }
        }
        let search_node = target::id(Target::Search);
        if node == search_box_clear_node(search_node) {
            let desc = self.search_box_desc();
            let outcome = reduce_search_box(
                &desc,
                &mut self.state.search.inner,
                &SearchBoxEvent::ClickClear,
            );
            if outcome.handled {
                self.state.search.touch();
                self.sync_editor_scroll(EditorId::Search);
                self.pending_focus = Some(search_node);
                self.state.bump();
            }
            return;
        }
        if node == SEARCH_CLEAR_HISTORY_NODE {
            self.state.search.inner.clear_history();
            self.state.search_history_targets.clear();
            self.pending_focus = Some(search_node);
            self.state.bump();
            return;
        }
        if let Some(idx) = decode_search_history_delete_node(node) {
            let desc = self.search_box_desc();
            let history_id = self
                .state
                .search
                .inner
                .resolve_items(&desc)
                .get(idx)
                .filter(|entry| entry.is_history)
                .map(|entry| entry.item.id.clone());
            if let Some(id) = history_id {
                let outcome = reduce_search_box(
                    &desc,
                    &mut self.state.search.inner,
                    &SearchBoxEvent::ClickDeleteHistory { id },
                );
                if let Some(deleted_id) = outcome.history_deleted.as_deref() {
                    self.state.search_history_targets.remove(deleted_id);
                }
                if outcome.handled {
                    self.pending_focus = Some(search_node);
                    self.state.bump();
                }
            }
            return;
        }
        if let Some(idx) = decode_search_row_node(node) {
            let query_before = self.state.search.text().to_owned();
            let desc = self.search_box_desc();
            let outcome = reduce_search_box(
                &desc,
                &mut self.state.search.inner,
                &SearchBoxEvent::ClickItem { index: idx },
            );
            if let Some(submitted_id) = outcome.submitted.as_deref() {
                self.activate_search_submission(submitted_id, &query_before);
            }
            return;
        }
        if let Some(target) = target::decode(node) {
            self.click_target(target, position);
        }
    }

    /// 上次归约引发的焦点请求（如有）。
    pub fn take_focus_request(&mut self) -> Option<u64> {
        self.pending_focus.take()
    }

    /// 上次归约是否请求失焦。
    pub fn take_blur_request(&mut self) -> bool {
        core::mem::take(&mut self.pending_blur)
    }

    /// 悬停控件是否捕获指针，使窗口调整大小边框必须让步而非抢走按压或悬停。
    ///
    #[must_use]
    pub fn hover_captures_pointer(&self, node: Option<u64>) -> bool {
        let Some(node) = node else {
            return false;
        };
        if node == NAV_SCROLLBAR_THUMB_NODE || node == NAV_SCROLLBAR_TRACK_NODE {
            return true;
        }
        matches!(
            target::decode(node),
            Some(
                Target::ContentScrollbar
                    | Target::ParityListScrollbar
                    | Target::Knob(..)
                    | Target::Demo(..)
            )
        )
    }
    /// 开始拖拽页面滚动条滑块。
    ///
    /// 按在滑块上会从当前位置抓取它；按在轨道上则会把滑块跳转到指针位置。
    ///
    fn begin_scrollbar_drag(&mut self, position: Vec2) {
        let Some(bar) = self.scrollbar else {
            return;
        };
        let thumb_top = bar.thumb_top(self.state.content_scroll);
        let grab = position.y - thumb_top;
        self.scroll_drag = Some(grab);
        if !(0.0..=bar.thumb_h).contains(&grab) {
            // 按在轨道上——无论在滑块上方还是下方——都会将滑块中心对齐到指针并从该处继续拖拽。
            // 过去只检查 `grab > thumb_h` 导致滑块上方点击存入负的抓取偏移，
            // 并在下次移动时使页面发生跳变。
            //
            let centred = position.y - bar.thumb_h * 0.5;
            let scroll = bar.scroll_for(centred);
            if (scroll - self.state.content_scroll).abs() > 0.01 {
                self.state.content_scroll = scroll;
                self.state.bump();
            }
            self.scroll_drag = Some(bar.thumb_h * 0.5);
        }
    }

    /// 开始拖拽虚拟列表卡片的滚动条滑块。
    fn begin_list_scrollbar_drag(&mut self, card: usize, position: Vec2) {
        let Some(bar) = self.list_scrollbar(card) else {
            return;
        };
        let thumb_top = bar.thumb_top(self.state.demo.list_scroll[card]);
        let grab = position.y - thumb_top;
        self.list_scroll_drag = Some((card, grab));
        if !(0.0..=bar.thumb_h).contains(&grab) {
            let centred = position.y - bar.thumb_h * 0.5;
            let scroll = bar.scroll_for(centred);
            if (scroll - self.state.demo.list_scroll[card]).abs() > 0.01 {
                self.state.demo.list_scroll[card] = scroll;
                self.state.bump();
            }
            self.list_scroll_drag = Some((card, bar.thumb_h * 0.5));
        }
    }

    /// 开始拖拽 Parity 检视台左侧用例列表滚动条滑块，或点击轨道跳转。
    fn begin_parity_list_scrollbar_drag(&mut self, position: Vec2) {
        let Some(bar) = self.state.parity_inspector.list_scrollbar.get() else {
            return;
        };
        let thumb_top = bar.thumb_top(self.state.parity_inspector.list_scroll);
        let grab = position.y - thumb_top;
        self.parity_list_scroll_drag = Some(grab);
        if !(0.0..=bar.thumb_h).contains(&grab) {
            let centred = position.y - bar.thumb_h * 0.5;
            let scroll = bar.scroll_for(centred);
            if (scroll - self.state.parity_inspector.list_scroll).abs() > 0.01 {
                self.state.parity_inspector.list_scroll = scroll;
                self.state.bump();
            }
            self.parity_list_scroll_drag = Some(bar.thumb_h * 0.5);
        }
    }

    /// 计算组件详情页可拖拽滚动条的轨道矩形、滑块高度与当前百分比（`0.0..=100.0`）。
    fn sandbox_scrollbar_metrics(
        &self,
        id: WidgetCatalogId,
        card: usize,
    ) -> Option<(Rect, f32, f32)> {
        let stage = self.state.sandbox.stage_rect(id)?;
        let example = PageId::Components.examples().get(card)?;
        let pct_spec = example.knobs.first()?;
        let pct = self
            .state
            .knob(PageId::Components, card, 0, pct_spec)
            .clamp(0.0, 100.0);
        match id {
            WidgetCatalogId::ScrollView => {
                // 禁用态或 Hidden 策略下不可交互。
                if example
                    .knobs
                    .get(2)
                    .is_some_and(|spec| self.state.knob(PageId::Components, card, 2, spec) >= 0.5)
                {
                    return None;
                }
                if example.knobs.get(1).is_some_and(|spec| {
                    (self.state.knob(PageId::Components, card, 1, spec).round() as usize) % 3 == 2
                }) {
                    return None;
                }
                let desc =
                    unbound_widgets::ScrollViewDesc::new(stage, Vec2::new(stage.size.x, 1200.0));
                let track = desc.track_rect(false);
                let thumb = desc.thumb_rect(Vec2::ZERO, false);
                Some((track, thumb.height(), pct))
            }
            WidgetCatalogId::ScrollViewer => {
                if example
                    .knobs
                    .get(1)
                    .is_some_and(|spec| self.state.knob(PageId::Components, card, 1, spec) >= 0.5)
                {
                    return None;
                }
                let pad = 6.0;
                let inner_h = (stage.size.y - pad * 2.0).max(1.0);
                let track_w = 8.0_f32.min((stage.size.x - pad * 2.0).max(0.0));
                let track = Rect::new(
                    stage.origin.x + stage.size.x - pad - track_w,
                    stage.origin.y + pad,
                    track_w.max(12.0),
                    inner_h,
                );
                let thumb_h = (inner_h * 0.45).clamp(24.0, inner_h);
                Some((track, thumb_h, pct))
            }
            WidgetCatalogId::AnnotatedScrollBar => {
                if example
                    .knobs
                    .get(2)
                    .is_some_and(|spec| self.state.knob(PageId::Components, card, 2, spec) >= 0.5)
                {
                    return None;
                }
                let bar_x = stage.origin.x + (stage.size.x - 16.0).max(0.0) * 0.72;
                let as_r = Rect::new(bar_x, stage.origin.y, 16.0, stage.size.y.max(100.0));
                let thumb_h = (as_r.size.y * 0.16).clamp(18.0, as_r.size.y);
                Some((as_r, thumb_h, pct))
            }
            _ => None,
        }
    }

    /// 开始拖拽组件详情页中的滚动条滑块，或点击轨道跳转并继续拖拽。
    fn begin_sandbox_scrollbar_drag(&mut self, id: WidgetCatalogId, card: usize, position: Vec2) {
        let Some((track, thumb_h, pct)) = self.sandbox_scrollbar_metrics(id, card) else {
            return;
        };
        let hit_band = Rect::new(
            track.origin.x - 6.0,
            track.origin.y,
            track.size.x + 12.0,
            track.size.y,
        );
        if !hit_band.contains_point(position) {
            return;
        }
        let span = (track.size.y - thumb_h).max(1.0);
        let thumb_top = track.origin.y + span * (pct / 100.0);
        let grab = position.y - thumb_top;
        if (0.0..=thumb_h).contains(&grab) {
            self.sandbox_scroll_drag = Some((id, card, grab));
        } else {
            let centred_grab = thumb_h * 0.5;
            self.sandbox_scroll_drag = Some((id, card, centred_grab));
            self.update_sandbox_scrollbar_drag(id, card, position.y, centred_grab);
        }
    }

    /// 按拖拽指针纵坐标更新组件详情页滚动条对应的旋钮百分比。
    fn update_sandbox_scrollbar_drag(
        &mut self,
        id: WidgetCatalogId,
        card: usize,
        pointer_y: f32,
        grab: f32,
    ) {
        let Some((track, thumb_h, prev_pct)) = self.sandbox_scrollbar_metrics(id, card) else {
            return;
        };
        let span = (track.size.y - thumb_h).max(1.0);
        let next_pct = (((pointer_y - grab - track.origin.y) / span).clamp(0.0, 1.0)) * 100.0;
        if (next_pct - prev_pct).abs() > 0.01 {
            self.state.set_knob(PageId::Components, card, 0, next_pct);
        }
    }

    /// 在组件详情页的 `ScrollView` / `ScrollViewer` 舞台上响应鼠标滚轮并同步旋钮百分比。
    fn wheel_sandbox_scrollbar(&mut self, id: WidgetCatalogId, delta_y: f32) -> bool {
        let Some(card) = PageId::Components
            .examples()
            .iter()
            .position(|ex| matches!(ex.demo, pages::DemoKind::Component { id: cid } if cid == id))
        else {
            return false;
        };
        let Some((_, _, prev_pct)) = self.sandbox_scrollbar_metrics(id, card) else {
            return false;
        };
        let next_pct = (prev_pct - delta_y * 6.0).clamp(0.0, 100.0);
        if (next_pct - prev_pct).abs() > 0.01 {
            self.state.set_knob(PageId::Components, card, 0, next_pct);
            return true;
        }
        false
    }

    /// 开始按压捕获式交互。
    ///
    /// 仅需要*捕获*指针的控件在按压时响应：内容滚动条、滑块与可拖拽演示舞台。
    /// 所有离散控件均等待释放，因此按下按钮后拖离绝不会激活它。
    ///
    ///
    fn begin_press_target(&mut self, target: Target, position: Vec2) {
        // 文本编辑器在按下时就定位插入符并开始拖拽选择；
        // 只有真实按压才捕获拖拽，点击报告绝不进入该状态。
        if let Some(id) = Self::editor_for_target(target) {
            self.focus_editor_at(id, target::id(target), position, false);
            self.drag_editor = Some((id, target::id(target)));
            return;
        }
        match target {
            Target::ContentScrollbar => {
                self.begin_scrollbar_drag(position);
            }
            Target::ParityListScrollbar => {
                self.begin_parity_list_scrollbar_drag(position);
            }
            Target::Knob(page, card, knob) => {
                // 仅滑块捕获指针。开关或复选框属于离散控件，等待释放。
                //
                if knob_spec(page, card, knob)
                    .and_then(|spec| spec.range())
                    .is_some()
                {
                    self.dragging_range = Some(target::id(target));
                    self.update_range(target::id(target), position);
                }
            }
            Target::Demo(page, card, part) => {
                self.press_demo(page, card, part, position);
            }
            _ => {}
        }
    }

    /// 激活控件。
    ///
    /// 外壳的所有离散动作均在此发生：导航、主题与缩放切换、开关、分段选项、
    /// 代码面板与窗口按钮。路由器仅当释放在被按压的控件上且按压从未转为拖拽时才上报点击，
    /// 因此拖离的按压不会产生任何效果。
    ///
    ///
    fn click_target(&mut self, target: Target, position: Vec2) {
        // 菜单打开时，点击菜单项执行动作，点击其他位置只负责关闭菜单。
        if self.menu.is_open() {
            if let Target::EditorMenuItem(index) = target {
                self.activate_editor_menu_item(usize::from(index));
            } else {
                self.close_editor_menu(unbound_widgets::context_menu::ContextClose::ClickOutside);
            }
            return;
        }
        if let Some(id) = Self::editor_for_target(target) {
            self.focus_editor_at(id, target::id(target), position, false);
            return;
        }
        match target {
            Target::NavPage(_)
            | Target::NavCategory(_)
            | Target::NavComponent(_)
            | Target::ContentNavPage(_)
            | Target::ContentNavCategory(_)
            | Target::ContentNavComponent(_) => {
                // 将内容区隔离目标归一化到对应的侧边栏导航项 ID，驱动 NavigationView 同步选中与展开状态。
                let sidebar_target = match target {
                    Target::ContentNavPage(page_idx) => Target::NavPage(page_idx),
                    Target::ContentNavCategory(cat_idx) => Target::NavCategory(cat_idx),
                    Target::ContentNavComponent(comp_idx) => Target::NavComponent(comp_idx),
                    other => other,
                };
                let nav_desc = build_navigation_view_desc(
                    &self.state,
                    self.layout.viewport,
                    None,
                    self.nav_view.is_pane_open,
                );
                self.nav_view
                    .invoke_item(&nav_desc, target::id(sidebar_target));
                self.drain_navigation_view_events();
                // 首页、面包屑或分类索引页内直接点击的卡片可能不在当前折叠展开的树视图中，兜底确保直达。
                match sidebar_target {
                    Target::NavCategory(cat_idx) => {
                        if let Some(cat) = ControlCategory::from_index(cat_idx as usize) {
                            if self.state.active_page != PageId::Components
                                || self.state.active_category != Some(cat)
                                || self.state.active_component.is_some()
                            {
                                self.navigate_to_category(Some(cat));
                            }
                        }
                    }
                    Target::NavComponent(comp_idx) => {
                        if let Some(&id) = WidgetCatalogId::ALL.get(comp_idx as usize) {
                            if self.state.active_component != Some(id) {
                                self.navigate_to_component(id);
                            }
                        }
                    }
                    Target::NavPage(page_idx) => {
                        let page = PageId::from_index(page_idx as usize);
                        if self.state.active_page != page
                            || (page == PageId::Components
                                && (self.state.active_component.is_some()
                                    || self.state.active_category.is_some()))
                        {
                            self.navigate(page);
                        }
                    }
                    _ => {}
                }
            }
            Target::ControlFilter(filter) => {
                self.state.control_origin_filter = match filter {
                    1 => Some(ControlClass::Baseline),
                    2 => Some(ControlClass::Community),
                    3 => Some(ControlClass::Exclusive),
                    _ => None,
                };
                self.state.content_scroll = 0.0;
                self.state.bump();
            }
            Target::ControlOriginFilter(filter) => {
                let selected = if filter == 0 {
                    None
                } else {
                    ControlOrigin::ALL.get((filter - 1) as usize).copied()
                };
                self.state.control_specific_origin_filter = selected;
                if let Some(origin) = selected {
                    if self
                        .state
                        .control_origin_filter
                        .is_some_and(|class| class != origin.default_class())
                    {
                        self.state.control_origin_filter = None;
                    }
                }
                self.state.content_scroll = 0.0;
                self.state.bump();
            }
            Target::NavTreeModeToggle(mode) => {
                self.state.nav_tree_mode = if mode == 1 {
                    crate::state::NavTreeMode::ByOrigin
                } else {
                    crate::state::NavTreeMode::ByCategory
                };
                let was_open = self.nav_view.is_pane_open;
                let animations_enabled = self.nav_view.animations_enabled;
                let next_desc =
                    build_navigation_view_desc(&self.state, self.layout.viewport, None, was_open);
                let mut next_nav = NavigationViewState::from_desc(&next_desc);
                next_nav.animations_enabled = animations_enabled;
                next_nav.is_pane_open = was_open;
                next_nav.snap_animations(&next_desc);
                self.nav_view = next_nav;
                self.state.bump();
            }
            Target::NavOrigin(origin_idx) => {
                if let Some(&origin) = ControlOrigin::ALL.get(origin_idx as usize) {
                    self.state.navigate_to_origin(origin);
                }
            }
            Target::RoadmapFilterToggle(mode) | Target::ControlPlannedToggle(mode) => {
                self.state.include_planned_controls = mode != 0;
                self.state.content_scroll = 0.0;
                let was_open = self.nav_view.is_pane_open;
                let animations_enabled = self.nav_view.animations_enabled;
                let next_desc =
                    build_navigation_view_desc(&self.state, self.layout.viewport, None, was_open);
                let mut next_nav = NavigationViewState::from_desc(&next_desc);
                next_nav.animations_enabled = animations_enabled;
                next_nav.is_pane_open = was_open;
                next_nav.snap_animations(&next_desc);
                self.nav_view = next_nav;
                self.state.bump();
            }
            Target::NavRoadmap(idx) | Target::ContentNavRoadmap(idx) => {
                self.state.navigate_to_roadmap(idx as usize);
            }
            Target::FavoriteToggle(comp_idx) => {
                if let Some(&id) = WidgetCatalogId::ALL.get(comp_idx as usize) {
                    self.state.toggle_favorite(id);
                }
            }
            Target::HomeQuickTab(tab) => {
                self.state.home_quick_tab = tab.min(1);
                self.state.bump();
            }
            Target::NavLabGroup(_) => {
                let nav_desc = build_navigation_view_desc(
                    &self.state,
                    self.layout.viewport,
                    None,
                    self.nav_view.is_pane_open,
                );
                self.nav_view.invoke_item(&nav_desc, target::id(target));
                self.drain_navigation_view_events();
                self.state.bump();
            }
            Target::NavToggle => {
                if self.state.active_page == PageId::Settings {
                    let return_page = self
                        .page_before_settings
                        .take()
                        .filter(|&page| page != PageId::Settings)
                        .unwrap_or(PageId::Home);
                    self.navigate(return_page);
                    self.state.bump();
                } else {
                    let nav_desc = build_navigation_view_desc(
                        &self.state,
                        self.layout.viewport,
                        None,
                        self.nav_view.is_pane_open,
                    );
                    self.nav_view.toggle_pane(&nav_desc);
                    self.drain_navigation_view_events();
                    self.state.bump();
                }
            }
            Target::Theme(_) => {
                let next_pref =
                    pages::settings::current_theme_preference(&self.state).cycle_four_state();
                pages::settings::set_showcase_theme_preference(&mut self.state, next_pref);
                self.state.bump();
            }
            Target::ZoomMenu => {
                self.state.zoom_dropdown_open = !self.state.zoom_dropdown_open;
                self.state.lang_dropdown_open = false;
                self.state.bump();
            }
            Target::Zoom(step) => {
                let idx = (step as usize).min(ZOOM_STEPS.len() - 1);
                self.state.zoom_step = idx;
                self.state.custom_ui_scale = None;
                let _ = self.state.settings_controller.update_builtin(
                    unbound_settings::BuiltinModuleId::Display,
                    unbound_ui::settings::WriteUrgency::Discrete,
                    |data| {
                        data.display.ui_scale = ZOOM_STEPS[idx];
                    },
                );
                self.state.zoom_dropdown_open = false;
                self.state.bump();
            }
            Target::LangMenu => {
                self.state.lang_dropdown_open = !self.state.lang_dropdown_open;
                self.state.zoom_dropdown_open = false;
                self.state.bump();
            }
            Target::Lang(idx) => {
                self.state
                    .set_locale(unbound_app::Locale::from_index(idx as usize));
            }
            Target::Snap => {
                self.state.pixel_snap = !self.state.pixel_snap;
                self.state.bump();
            }
            Target::Hud => {
                self.state.show_hud = !self.state.show_hud;
                self.state.bump();
            }
            Target::DevTools => {
                self.pending_devtools_toggle = true;
                self.state.bump();
            }
            Target::HudOverlay => {}
            Target::Search => {
                self.focus_editor_at(
                    EditorId::Search,
                    target::id(Target::Search),
                    position,
                    false,
                );
            }
            Target::FpsPreset(index) => {
                let fps = [60, 120, 144, 240, 0][usize::from(index).min(4)];
                self.state.set_fps_limit(fps);
                self.state.fps_input.blur();
            }
            Target::FpsInput => {
                self.focus_editor_at(EditorId::Fps, target::id(Target::FpsInput), position, false);
            }
            Target::EditorMenuItem(_) => {}
            Target::Footer(_) => {
                let nav_desc = build_navigation_view_desc(
                    &self.state,
                    self.layout.viewport,
                    None,
                    self.nav_view.is_pane_open,
                );
                self.nav_view.invoke_item(&nav_desc, target::id(target));
                self.drain_navigation_view_events();
            }
            Target::SearchResult(page) => self.navigate(PageId::from_index(page as usize)),
            Target::SearchComponent(index) => {
                if let Some(&id) = unbound_widgets::WidgetCatalogId::ALL.get(index as usize) {
                    self.navigate_to_component(id);
                }
            }
            Target::Knob(page, card, knob) => {
                // 滑块已由按压和拖拽移动过；开关或复选框在此处翻转。
                //
                if knob_spec(page, card, knob)
                    .and_then(|spec| spec.range())
                    .is_none()
                {
                    let page_id = PageId::from_index(page as usize);
                    if let Some(spec) = knob_spec(page, card, knob) {
                        let current = self
                            .state
                            .knob(page_id, card as usize, knob as usize, &spec);
                        let next_val = if current > 0.5 { 0.0 } else { 1.0 };
                        self.state
                            .set_knob(page_id, card as usize, knob as usize, next_val);
                        if page_id == PageId::Components
                            && card as usize
                                == pages::components::component_card_index(
                                    WidgetCatalogId::CalendarView,
                                )
                        {
                            match knob {
                                3 => {
                                    self.state.sandbox.calendar_view.is_today_highlighted =
                                        next_val > 0.5;
                                }
                                4 => {
                                    self.state
                                        .sandbox
                                        .set_calendar_blackouts_enabled(next_val > 0.5);
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            Target::KnobOption(page, card, knob, option) => {
                self.state.set_knob(
                    PageId::from_index(page as usize),
                    card as usize,
                    knob as usize,
                    option as f32,
                );
                // 缓动演示的预设分段控件将引擎的标准曲线加载到交互式编辑器中。
                //
                if PageId::from_index(page as usize) == PageId::Corners && card == 0 && knob == 0 {
                    let synced_n = match option {
                        1 => Some(unbound_math::CORNER_N_BEVEL),
                        2 => Some(unbound_math::CORNER_N_ROUND),
                        3 => Some(unbound_math::CORNER_N_XIAOMI),
                        4 => Some(unbound_math::CORNER_N_IOS_SQUIRCLE),
                        _ => None,
                    };
                    if let Some(n) = synced_n {
                        self.state.set_knob(PageId::Corners, 0, 1, n);
                    }
                }
                if PageId::from_index(page as usize) == PageId::Springs && card == 1 && knob == 0 {
                    let bezier = match option {
                        0 => CubicBezier::EASE,
                        2 => CubicBezier::LINEAR,
                        _ => CubicBezier::EASE_OUT,
                    };
                    self.state.demo.curve_editor = CurveEditorState::with_points(
                        Vec2::new(bezier.x1, bezier.y1),
                        Vec2::new(bezier.x2, bezier.y2),
                    );
                }
                if PageId::from_index(page as usize) == PageId::Components
                    && card as usize
                        == pages::components::component_card_index(WidgetCatalogId::CalendarView)
                {
                    match knob {
                        0 => {
                            let mode = match option {
                                0 => unbound_widgets::CalendarSelectionMode::None,
                                2 => unbound_widgets::CalendarSelectionMode::Multiple,
                                3 => unbound_widgets::CalendarSelectionMode::Range,
                                _ => unbound_widgets::CalendarSelectionMode::Single,
                            };
                            self.state.sandbox.calendar_view.set_mode(mode);
                        }
                        1 => {
                            self.state.sandbox.calendar_view.display_mode = match option {
                                1 => unbound_widgets::CalendarDisplayMode::Year,
                                2 => unbound_widgets::CalendarDisplayMode::Decade,
                                _ => unbound_widgets::CalendarDisplayMode::Month,
                            };
                        }
                        2 => {
                            let first_day = if option == 1 { 1 } else { 0 };
                            self.state
                                .sandbox
                                .calendar_view
                                .set_first_day_of_week(first_day);
                        }
                        _ => {}
                    }
                }
            }
            Target::Code(page, card) => {
                self.state
                    .toggle_code(PageId::from_index(page as usize), card);
            }
            Target::Demo(page, card, part) => {
                self.click_demo(page, card, part, position);
            }
            Target::WindowMinimize => {
                self.pending_window = Some(WindowCommand::Minimize);
            }
            Target::WindowMaximize => {
                self.pending_window = Some(WindowCommand::ToggleMaximize);
            }
            Target::WindowClose => {
                self.pending_window = Some(WindowCommand::Close);
            }
            Target::ContentScrollbar | Target::ParityListScrollbar => {
                // 滚动条在按压时生效，而非释放时。
            }
            Target::ShellUpdateBanner | Target::ShellUpdateBadge => {
                // 主壳层全局更新横幅与徽标点击由 `runtime_app::handle_shell_updater_click` 消费。
            }
        }
    }

    /// 通过键盘激活控件。
    ///
    /// 键盘无法拖拽，因此滑块跳转到指针位置，而非跟随拖拽。
    ///
    fn activate_target(&mut self, target: Target, position: Vec2) {
        match target {
            Target::Knob(page, card, knob)
                if knob_spec(page, card, knob)
                    .and_then(|spec| spec.range())
                    .is_some() =>
            {
                self.update_range(target::id(target), position);
            }
            _ => self.click_target(target, position),
        }
    }

    fn press_demo(&mut self, page: u8, card: u8, part: u16, position: Vec2) {
        let page = PageId::from_index(page as usize);
        if page == PageId::Viewport && part == 1 {
            self.panning = Some(position);
        }
        if page == PageId::Marquee && part == 1 {
            self.state.demo.marquee = Some((position, position));
            self.state.bump();
        }
        if page == PageId::DragDrop && card == 0 && (1..=4).contains(&part) {
            self.state.demo.drag_active = Some(part as usize - 1);
            self.state.demo.drag_position = Some(position);
            self.state.bump();
        }
        if page == PageId::DragDrop
            && card == pages::layout::PANEL_STACK_CARD
            && (pages::layout::PANEL_STACK_HEADER_BASE..pages::layout::PANEL_STACK_HEADER_BASE + 10)
                .contains(&part)
        {
            let idx = (part - pages::layout::PANEL_STACK_HEADER_BASE) as usize;
            let ordered = self.state.demo.panel_stack.ordered_items();
            if let Some(item) = ordered.get(idx) {
                let items = self.state.demo.panel_stack.items.clone();
                let modifiers = unbound_widgets::PointerModifiers {
                    alt: self.alt_held,
                    ..unbound_widgets::PointerModifiers::default()
                };
                let now_ms = self.clock_ms();
                let _ = self
                    .state
                    .demo
                    .panel_stack
                    .stack
                    .begin_header_press_at(&item.id, position, modifiers, true, &items, now_ms);
                self.state.bump();
            }
        }
        if page == PageId::Overlays && card == pages::layout::RESIZABLE_POPUPS_CARD {
            if let Some((is_modal, handle)) = pages::layout::decode_resizable_handle_part(part) {
                let scope_idx = self.resizable_popups_scope_idx();
                let (popup_key, spec, mode, default_size) = if is_modal {
                    (
                        pages::layout::RESIZABLE_MODAL_KEY,
                        pages::layout::resizable_modal_spec(scope_idx),
                        unbound_app::ResizeBehaviorMode::SymmetricCenter,
                        pages::layout::RESIZABLE_MODAL_DEFAULT_SIZE,
                    )
                } else {
                    (
                        pages::layout::RESIZABLE_FLYOUT_KEY,
                        pages::layout::resizable_flyout_spec(scope_idx),
                        unbound_app::ResizeBehaviorMode::SingleEdge,
                        pages::layout::RESIZABLE_FLYOUT_DEFAULT_SIZE,
                    )
                };
                let rp = &mut self.state.demo.resizable_popups;
                let bounds = unbound_app::ResolvedResizeBounds::from_viewport(
                    &spec,
                    default_size,
                    Vec2::new(600.0, 400.0),
                    8.0,
                );
                let start_size = rp
                    .session
                    .resolve_desired_size(popup_key, &spec, &rp.store)
                    .map_or(default_size, |axes| {
                        axes.resolve_with_fallback(default_size)
                    });
                let _ = rp
                    .session
                    .begin_drag(popup_key, &spec, handle, mode, position, start_size, bounds);
                rp.last_feedback = format!(
                    "Dragging {handle:?} from {:.0}x{:.0} dp",
                    start_size.x, start_size.y
                );
                self.state.bump();
            }
        }
        if page == PageId::ListView && part == 200 {
            self.begin_list_scrollbar_drag(card as usize, position);
        }
        if page == PageId::Components {
            if let Some(example) = PageId::Components.examples().get(card as usize) {
                if let pages::DemoKind::Component { id } = example.demo {
                    if matches!(
                        id,
                        WidgetCatalogId::ScrollView
                            | WidgetCatalogId::ScrollViewer
                            | WidgetCatalogId::AnnotatedScrollBar
                    ) {
                        self.begin_sandbox_scrollbar_drag(id, card as usize, position);
                        return;
                    }
                }
            }
        }
        if matches!(page, PageId::Sliders | PageId::Components) {
            if let Some(zone) = self
                .ranges
                .iter()
                .find(|zone| zone.node == target::id(Target::Demo(page.index() as u8, card, part)))
            {
                self.dragging_range = Some(zone.node);
                self.update_range(zone.node, position);
            }
        }
        if page == PageId::Springs && card == 1 && part == 1 {
            if let Some(rect) = demo_rect(self, page, card, part) {
                let desc = CurveEditorDesc::new(rect);
                let curve = &mut self.state.demo.curve_editor;
                let handle = if (position - desc.to_screen(curve.p1())).length_squared()
                    <= (position - desc.to_screen(curve.p2())).length_squared()
                {
                    CurveHandle::P1
                } else {
                    CurveHandle::P2
                };
                curve.begin(handle);
                curve.drag_to(desc.from_screen(position));
                self.state.bump();
            }
        }
    }

    fn click_demo(&mut self, page: u8, card: u8, part: u16, position: Vec2) {
        let page = PageId::from_index(page as usize);
        // 帧率栏由 Telemetry 与 Settings 共用，并在两个页面上使用相同的部件 ID。
        //
        if matches!(page, PageId::Telemetry | PageId::Settings) {
            match part {
                20..=24 => {
                    let fps = [60, 120, 144, 240, 0][(part - 20) as usize];
                    self.state.set_fps_limit(fps);
                    self.state.fps_input.blur();
                    return;
                }
                30 => {
                    let limit = self.state.fps_limit.to_string();
                    self.focus_editor(EditorId::Fps, target::id(Target::FpsInput));
                    self.state.fps_input.edit.set_text(limit);
                    self.state.fps_input.edit.select_all();
                    self.state.bump();
                    return;
                }
                _ => {}
            }
        }
        match page {
            PageId::Parity => {
                use pages::parity_report::{
                    BACKDROP_FILTER_PART, CASE_ROW_BASE, CURTAIN_AUTO_PART, CURTAIN_DIR_PART,
                    CURTAIN_LOCK_PART, CURTAIN_STAGE_PART, DISABLED_TOGGLE_PART,
                    OVERLAY_SOURCE_BASE, OVERLAY_SPLIT_BASE, ParityStatusFilter, ParityViewMode,
                    REFRESH_PART, RESET_FILTER_PART, SORT_MODE_PART, STATUS_FILTER_BASE,
                    THEME_FILTER_PART, VIEW_MODE_BASE, ZOOM_BASE,
                };
                if part == REFRESH_PART {
                    self.state.demo.parity_reload = true;
                    self.state.parity_inspector.initialized_for_report = false;
                    self.state.bump();
                } else if (STATUS_FILTER_BASE..STATUS_FILTER_BASE + 6).contains(&part) {
                    if let Some(f) = ParityStatusFilter::from_index(part - STATUS_FILTER_BASE) {
                        self.state.parity_inspector.status_filter = f;
                        self.state.parity_inspector.list_scroll = 0.0;
                        self.state.bump();
                    }
                } else if part == THEME_FILTER_PART {
                    self.state.parity_inspector.theme_filter =
                        self.state.parity_inspector.theme_filter.next();
                    self.state.parity_inspector.list_scroll = 0.0;
                    self.state.bump();
                } else if part == BACKDROP_FILTER_PART {
                    self.state.parity_inspector.backdrop_filter =
                        self.state.parity_inspector.backdrop_filter.next();
                    self.state.parity_inspector.list_scroll = 0.0;
                    self.state.bump();
                } else if part == SORT_MODE_PART {
                    self.state.parity_inspector.sort_mode =
                        self.state.parity_inspector.sort_mode.toggled();
                    self.state.bump();
                } else if part == DISABLED_TOGGLE_PART {
                    let next = !self.state.parity_inspector.show_disabled;
                    self.state.parity_inspector.show_disabled = next;
                    self.state.parity_inspector.list_scroll = 0.0;
                    if let (Some(report), Some(cur_name)) = (
                        self.state.demo.parity_report.as_ref(),
                        self.state.parity_inspector.selected_case.clone(),
                    ) {
                        if let Some(cur) = report.cases.iter().find(|c| c.name == cur_name) {
                            let target_state = if next { "disabled" } else { "normal" };
                            if let Some(matched) = report.cases.iter().find(|c| {
                                c.control == cur.control
                                    && c.theme == cur.theme
                                    && c.backdrop == cur.backdrop
                                    && c.state == target_state
                            }) {
                                self.state.parity_inspector.selected_case =
                                    Some(matched.name.clone());
                            }
                        }
                    }
                    self.state.bump();
                } else if part == RESET_FILTER_PART {
                    self.state.parity_inspector.reset_filters();
                    self.state.bump();
                } else if (VIEW_MODE_BASE..VIEW_MODE_BASE + 3).contains(&part) {
                    if let Some(m) = ParityViewMode::from_index(part - VIEW_MODE_BASE) {
                        self.state.parity_inspector.view_mode = m;
                        self.state.bump();
                    }
                } else if (ZOOM_BASE..ZOOM_BASE + 3).contains(&part) {
                    let zoom = [1u8, 2, 4][(part - ZOOM_BASE) as usize];
                    self.state.parity_inspector.zoom = zoom;
                    self.state.bump();
                } else if part == CURTAIN_STAGE_PART || part == CURTAIN_LOCK_PART {
                    self.state.parity_inspector.curtain_locked =
                        !self.state.parity_inspector.curtain_locked;
                    self.state.bump();
                } else if part == CURTAIN_AUTO_PART {
                    self.state.parity_inspector.curtain_auto_sweep =
                        !self.state.parity_inspector.curtain_auto_sweep;
                    if self.state.parity_inspector.curtain_auto_sweep {
                        self.state.parity_inspector.curtain_locked = false;
                    }
                    self.state.bump();
                } else if part == CURTAIN_DIR_PART {
                    self.state.parity_inspector.curtain_vertical =
                        !self.state.parity_inspector.curtain_vertical;
                    self.state.bump();
                } else if (OVERLAY_SOURCE_BASE..OVERLAY_SOURCE_BASE + 2).contains(&part) {
                    self.state.parity_inspector.overlay_show_heatmap =
                        (part - OVERLAY_SOURCE_BASE) == 1;
                    self.state.bump();
                } else if (OVERLAY_SPLIT_BASE..OVERLAY_SPLIT_BASE + 4).contains(&part) {
                    let split = [0.25f32, 0.50, 0.75, 1.0][(part - OVERLAY_SPLIT_BASE) as usize];
                    self.state.parity_inspector.overlay_split = split;
                    self.state.bump();
                } else if (CASE_ROW_BASE..REFRESH_PART).contains(&part) {
                    let row_idx = (part - CASE_ROW_BASE) as usize;
                    if let Some(report) = self.state.demo.parity_report.as_ref() {
                        let filtered = pages::parity_report::filtered_case_indices(
                            report,
                            &self.state.parity_inspector,
                            self.state.search.text(),
                        );
                        if let Some(&case_idx) = filtered.get(row_idx) {
                            self.state.parity_inspector.selected_case =
                                Some(report.cases[case_idx].name.clone());
                            self.state.bump();
                        }
                    }
                }
            }
            PageId::Home => match card {
                0 => match part {
                    1 => self.navigate_to_category(None),
                    2 => self.navigate(PageId::Viewport),
                    3 => self.navigate(PageId::Parity),
                    _ => {}
                },
                1 => {
                    if let Some((_, _, target, _)) =
                        pages::home::CAPABILITIES.get(part.saturating_sub(1) as usize)
                    {
                        self.navigate(*target);
                    }
                }
                2 => {
                    self.state.home_quick_tab = (part as u8).min(1);
                    self.state.bump();
                }
                3 => {
                    if let Some(cat) = ControlCategory::from_index(part as usize) {
                        self.navigate_to_category(Some(cat));
                    }
                }
                4 => {
                    if let Some(&id) = WidgetCatalogId::ALL.get(part as usize) {
                        self.navigate_to_component(id);
                    }
                }
                5 => {
                    if let Some(&id) = WidgetCatalogId::ALL.get(part as usize) {
                        self.state.toggle_favorite(id);
                    }
                }
                6 => {
                    if let Some(kind) =
                        crate::standalone_demo::StandaloneDemoKind::from_index(part as usize)
                    {
                        self.request_standalone_demo(kind);
                    }
                }
                _ => {}
            },
            PageId::Buttons => {
                if card == 0 {
                    self.state.demo.clicks = self.state.demo.clicks.wrapping_add(1);
                    self.state.bump();
                } else if (10..18).contains(&part) {
                    self.state.demo.selected_icon = part as usize - 10;
                    self.state.bump();
                }
            }
            PageId::Toggles => match part {
                1 => {
                    self.state.demo.toggle_a = !self.state.demo.toggle_a;
                    self.state.bump();
                }
                2 => {
                    self.state.demo.toggle_b = !self.state.demo.toggle_b;
                    self.state.bump();
                }
                10..=12 => {
                    self.state.demo.radio_choice = (part - 10) as usize;
                    self.state.bump();
                }
                20..=22 => {
                    self.state.demo.set_pill((part - 20) as usize);
                    self.state.bump();
                }
                30..=34 => {
                    self.state.demo.set_pill((part - 30) as usize);
                    self.state.bump();
                }
                _ => {}
            },
            PageId::TextField => {
                if part == 1 {
                    let node = target::id(Target::Demo(page.index() as u8, card, part));
                    self.focus_editor(EditorId::Demo, node);
                    self.state.bump();
                }
            }
            PageId::Fonts => {
                // BiDi 沙盒的自定义预设是真实的文本输入框：IME 必须像文本域页面那样
                // 组合进 `demo.text`，否则中日韩 / 阿拉伯语输入法永远只能输入 ASCII。
                //
                //
                if card == 2 && part == 1 {
                    let node = target::id(Target::Demo(page.index() as u8, card, part));
                    self.focus_editor(EditorId::Demo, node);
                    self.state.bump();
                }
            }
            PageId::Overlays if card == pages::layout::RESIZABLE_POPUPS_CARD => {
                let scope_idx = self.resizable_popups_scope_idx();
                match part {
                    pages::layout::RESIZABLE_RESET_FLYOUT_PART => {
                        let spec = pages::layout::resizable_flyout_spec(scope_idx);
                        let rp = &mut self.state.demo.resizable_popups;
                        let _ = rp.session.double_click_reset(
                            pages::layout::RESIZABLE_FLYOUT_KEY,
                            &spec,
                            &mut rp.store,
                        );
                        rp.reset_count = rp.reset_count.saturating_add(1);
                        rp.last_feedback = "Reset Flyout to default size".to_owned();
                        self.state.bump();
                    }
                    pages::layout::RESIZABLE_RESET_MODAL_PART => {
                        let spec = pages::layout::resizable_modal_spec(scope_idx);
                        let rp = &mut self.state.demo.resizable_popups;
                        let _ = rp.session.double_click_reset(
                            pages::layout::RESIZABLE_MODAL_KEY,
                            &spec,
                            &mut rp.store,
                        );
                        rp.reset_count = rp.reset_count.saturating_add(1);
                        rp.last_feedback = "Reset StandardModal to default size".to_owned();
                        self.state.bump();
                    }
                    pages::layout::RESIZABLE_RELEASE_SCOPED_PART => {
                        let rp = &mut self.state.demo.resizable_popups;
                        let cleared = rp
                            .store
                            .release_scope(pages::layout::RESIZABLE_DEMO_SCOPE_ID);
                        rp.scope_release_count = rp.scope_release_count.saturating_add(1);
                        rp.last_feedback =
                            format!("Released Scoped(#1) · cleared {cleared} entries");
                        self.state.bump();
                    }
                    _ => {}
                }
            }
            PageId::Overlays => match part {
                1 => {
                    self.state.demo.dropdown_open = !self.state.demo.dropdown_open;
                    self.state.demo.modal_open = false;
                    self.state.bump();
                }
                2 => {
                    self.state.demo.modal_open = !self.state.demo.modal_open;
                    self.state.demo.dropdown_open = false;
                    self.state.bump();
                }
                10..=12 => {
                    self.state.demo.dropdown_open = false;
                    self.state.bump();
                }
                20 | 21 => {
                    self.state.demo.modal_open = false;
                    self.state.bump();
                }
                _ => {}
            },
            PageId::ListView => {
                if (100..112).contains(&part) {
                    let card = card as usize;
                    let row = self.list_row_height(card);
                    let first = (self.state.demo.list_scroll[card] / row).floor() as usize;
                    self.state.demo.list_selected[card] = Some(first + (part - 100) as usize);
                    self.state.bump();
                }
            }
            PageId::Marquee => {
                if (10..22).contains(&part) {
                    let index = (part - 10) as usize;
                    self.state.demo.selected_nodes[index] = !self.state.demo.selected_nodes[index];
                    self.state.bump();
                }
            }
            PageId::Undo => match part {
                1 => self.state.undo(),
                2 => self.state.redo(),
                3 => self.state.push_history("Move node"),
                _ => {}
            },
            PageId::Springs if card == 0 => match part {
                1 => {
                    self.state.demo.spring_high = !self.state.demo.spring_high;
                    self.state
                        .demo
                        .spring
                        .set_target(if self.state.demo.spring_high {
                            1.0
                        } else {
                            0.0
                        });
                    self.state.bump();
                }
                2 => {
                    self.state.demo.spring.snap_to(0.0);
                    self.state.demo.spring_high = true;
                    self.state.demo.spring.set_target(1.0);
                    self.state.bump();
                }
                _ => {}
            },
            PageId::Springs if card == 3 && part == 1 => {
                self.navigate_to_icon_motion_section();
            }
            PageId::Icons if card == pages::icons::ICON_MOTION_SECTION as u8 => {
                use pages::icons::*;
                let sec = ICON_MOTION_SECTION;
                let ex = &ICONS_EXAMPLES[sec];
                match part {
                    PART_M2_EXPANDER => {
                        self.state.demo.icon_motion.expander_open =
                            !self.state.demo.icon_motion.expander_open;
                        self.state.bump();
                    }
                    PART_BENCH_PASSWORD_EYE => {
                        self.state.demo.icon_motion.password_revealed =
                            !self.state.demo.icon_motion.password_revealed;
                        self.state.bump();
                    }
                    PART_BENCH_SORT => {
                        self.state.demo.icon_motion.sort_dir =
                            (self.state.demo.icon_motion.sort_dir + 1) % 3;
                        self.state.bump();
                    }
                    PART_BENCH_COPY => {
                        self.state.demo.icon_motion.copied = !self.state.demo.icon_motion.copied;
                        self.state.bump();
                    }
                    p if (PART_BENCH_STAR_BASE..PART_BENCH_STAR_BASE + 5).contains(&p) => {
                        self.state.demo.icon_motion.rating_stars =
                            (p - PART_BENCH_STAR_BASE) as u8 + 1;
                        self.state.bump();
                    }
                    p if (PART_TABLE_SORT_BASE..PART_TABLE_SORT_BASE + 3).contains(&p) => {
                        let col = (p - PART_TABLE_SORT_BASE) as usize;
                        let im = &mut self.state.demo.icon_motion;
                        if im.sort_col == col {
                            im.sort_dir = (im.sort_dir + 1) % 3;
                        } else {
                            im.sort_col = col;
                            im.sort_dir = 1;
                        }
                        self.state.bump();
                    }
                    PART_TABLE_PREV => {
                        self.state.demo.icon_motion.table_offset =
                            self.state.demo.icon_motion.table_offset.saturating_sub(10);
                        self.state.bump();
                    }
                    PART_TABLE_NEXT => {
                        self.state.demo.icon_motion.table_offset =
                            (self.state.demo.icon_motion.table_offset + 10).min(40);
                        self.state.bump();
                    }
                    p if (PART_POLICY_SPEED_BASE..PART_POLICY_SPEED_BASE + 3).contains(&p) => {
                        let idx = (p - PART_POLICY_SPEED_BASE) as f32;
                        self.state.set_knob(PageId::Icons, sec, 0, idx);
                    }
                    PART_POLICY_REDUCED => {
                        let cur = self.state.knob(PageId::Icons, sec, 1, &ex.knobs[1]) > 0.5;
                        self.state
                            .set_knob(PageId::Icons, sec, 1, if cur { 0.0 } else { 1.0 });
                    }
                    PART_POLICY_DECORATIVE => {
                        let cur = self.state.knob(PageId::Icons, sec, 2, &ex.knobs[2]) > 0.5;
                        self.state
                            .set_knob(PageId::Icons, sec, 2, if cur { 0.0 } else { 1.0 });
                    }
                    PART_POLICY_MOVEMENT => {
                        let cur = self.state.knob(PageId::Icons, sec, 3, &ex.knobs[3]) > 0.5;
                        self.state
                            .set_knob(PageId::Icons, sec, 3, if cur { 0.0 } else { 1.0 });
                    }
                    PART_DAMAGE_TOGGLE => {
                        self.state.demo.icon_motion.damage_overlay =
                            !self.state.demo.icon_motion.damage_overlay;
                        self.pending_devtools_toggle = true;
                        self.state.bump();
                    }
                    _ => {}
                }
            }
            PageId::Springs if card == 2 => match part {
                1 => {
                    let expanded = self.state.demo.collapsible_pane.is_expanded_target();
                    self.state.demo.collapsible_pane.set_expanded(!expanded);
                    self.state.bump();
                }
                2 => {
                    self.state.demo.collapsible_pane.snap_to(0.0);
                    self.state.demo.collapsible_pane.appear();
                    self.state.bump();
                }
                3 => {
                    self.state.demo.collapsible_pane.expand();
                    self.state.bump();
                }
                4 => {
                    self.state.demo.collapsible_pane.collapse();
                    self.state.bump();
                }
                5 => {
                    self.state.demo.collapsible_pane.snap_to(1.0);
                    self.state.bump();
                }
                100..=199 => {
                    let id = u64::from(part - 100);
                    let roots = crate::state::collapsible_demo_tree_roots();
                    if self.state.demo.collapsible_tree.toggle_expanded(
                        id,
                        &roots,
                        crate::state::collapsible_demo_tree_children,
                    ) {
                        self.state.bump();
                    }
                }
                _ => {}
            },
            PageId::Springs if card == 4 => {
                let demo = &mut self.state.demo.presence_split;
                let policy = demo.motion_policy();
                match part {
                    1 => {
                        demo.popup_open = !demo.popup_open;
                        if demo.popup_open {
                            demo.popup_motion
                                .reverse_to_enter(unbound_anim::MotionCategory::Movement, policy);
                        } else {
                            demo.popup_motion
                                .reverse_to_exit(unbound_anim::MotionCategory::Movement, policy);
                        }
                        self.state.bump();
                    }
                    2 => {
                        demo.modal_dropdown_open = !demo.modal_dropdown_open;
                        self.state.bump();
                    }
                    3 => {
                        demo.split_vertical = !demo.split_vertical;
                        demo.split_crossfade = if policy
                            .should_snap_for(unbound_anim::MotionCategory::SurfaceFade, false)
                        {
                            1.0
                        } else {
                            0.0
                        };
                        self.state.bump();
                    }
                    4 => {
                        let labels = ["A", "B", "C", "D", "E", "F"];
                        if let Some(next) = labels
                            .iter()
                            .copied()
                            .find(|k| !demo.dynamic_panes.contains(k))
                        {
                            demo.dynamic_panes.push(next);
                        }
                        self.state.bump();
                    }
                    5 => {
                        if demo.dynamic_panes.len() > 1 {
                            demo.dynamic_panes.pop();
                        }
                        self.state.bump();
                    }
                    6 => {
                        if demo.dynamic_panes.len() > 1 {
                            demo.dynamic_panes.rotate_left(1);
                        }
                        self.state.bump();
                    }
                    7 => {
                        demo.ghost_policy = match demo.ghost_policy {
                            unbound_anim::GhostPolicy::Snapshot => {
                                unbound_anim::GhostPolicy::ShellPlaceholder
                            }
                            unbound_anim::GhostPolicy::ShellPlaceholder => {
                                unbound_anim::GhostPolicy::Suppress
                            }
                            unbound_anim::GhostPolicy::Suppress => {
                                unbound_anim::GhostPolicy::Snapshot
                            }
                        };
                        self.state.bump();
                    }
                    8 => {
                        demo.disable_movement = !demo.disable_movement;
                        self.state.bump();
                    }
                    9 => {
                        demo.disable_fade = !demo.disable_fade;
                        self.state.bump();
                    }
                    10 => {
                        demo.reduced_motion = !demo.reduced_motion;
                        self.state.bump();
                    }
                    11 => {
                        demo.suppression = if demo.suppression.is_empty() {
                            unbound_anim::PresenceSuppressionReason::PARENT_TRANSITION_ACTIVE
                        } else {
                            unbound_anim::PresenceSuppressionReason::NONE
                        };
                        self.state.bump();
                    }
                    _ => {}
                }
            }
            PageId::DragDrop if card == pages::layout::PANEL_STACK_CARD => {
                if (pages::layout::PANEL_STACK_TRAILING_ADD_BASE
                    ..pages::layout::PANEL_STACK_TRAILING_ADD_BASE + 10)
                    .contains(&part)
                {
                    let idx = (part - pages::layout::PANEL_STACK_TRAILING_ADD_BASE) as usize;
                    let ordered = self.state.demo.panel_stack.ordered_items();
                    if let Some(item) = ordered.get(idx) {
                        let id = item.id.clone();
                        self.state.demo.panel_stack.add_trailing_item(&id);
                        self.state.bump();
                    }
                }
            }
            PageId::DragDrop if card == 1 => {
                use pages::layout::{
                    WS_PART_ADD_TAB, WS_PART_LAUNCH_WORKBENCH, WS_PART_SPACE_BASE,
                    WS_PART_TAB_BASE, WS_PART_TOGGLE_ORIENTATION,
                };
                match part {
                    WS_PART_TOGGLE_ORIENTATION => {
                        self.state.demo.workspace_spaces.toggle_orientation();
                        let knob_v = if self.state.demo.workspace_spaces.vertical_tabs {
                            1.0
                        } else {
                            0.0
                        };
                        self.state.set_knob(PageId::DragDrop, 1, 0, knob_v);
                    }
                    WS_PART_ADD_TAB => {
                        self.state.demo.workspace_spaces.add_tab();
                        self.state.bump();
                    }
                    WS_PART_LAUNCH_WORKBENCH => {
                        self.request_standalone_demo(
                            crate::standalone_demo::StandaloneDemoKind::Workbench,
                        );
                    }
                    p if (WS_PART_TAB_BASE..WS_PART_SPACE_BASE).contains(&p) => {
                        self.state
                            .demo
                            .workspace_spaces
                            .select_tab((p - WS_PART_TAB_BASE) as usize);
                        self.state.bump();
                    }
                    p if (WS_PART_SPACE_BASE..WS_PART_SPACE_BASE + 16).contains(&p) => {
                        let idx = (p - WS_PART_SPACE_BASE) as usize;
                        self.state.demo.workspace_spaces.select_space(idx);
                        self.state.set_knob(PageId::DragDrop, 1, 1, idx as f32);
                    }
                    _ => {}
                }
            }
            PageId::A11y => {
                if (10..=12).contains(&part) {
                    self.state.demo.a11y_focus = (part - 10) as usize;
                    self.state.bump();
                }
            }
            PageId::Components => {
                if let Some(example) = PageId::Components.examples().get(card as usize) {
                    if let pages::DemoKind::Component { id } = example.demo {
                        let stage_rect = self.state.sandbox.stage_rect(id);
                        if crate::state::reduce_showcase_component(
                            id,
                            &mut self.state.sandbox,
                            Some(position),
                            stage_rect,
                            part,
                        ) {
                            if let Some(kind) = self.state.sandbox.take_pending_standalone_demo() {
                                self.request_standalone_demo(kind);
                            }
                            if id == WidgetCatalogId::CalendarView {
                                let dm = match self.state.sandbox.calendar_view.display_mode {
                                    unbound_widgets::CalendarDisplayMode::Month => 0.0,
                                    unbound_widgets::CalendarDisplayMode::Year => 1.0,
                                    unbound_widgets::CalendarDisplayMode::Decade => 2.0,
                                };
                                self.state
                                    .set_knob(PageId::Components, card as usize, 1, dm);
                            } else if id == WidgetCatalogId::SplitPane {
                                let ratio = self.state.sandbox.split_pane_ratio;
                                self.state
                                    .set_knob(PageId::Components, card as usize, 1, ratio);
                            }
                            self.state.bump();
                        }
                    }
                }
            }
            PageId::Systems => {
                if card == 0 && (100..100 + pages::SubsystemId::COUNT as u16).contains(&part) {
                    self.state.demo.selected_subsystem = (part - 100) as usize;
                    self.state.bump();
                } else if card == 3 {
                    use crate::pages::systems::{
                        TRAY_PART_CYCLE_ICON, TRAY_PART_CYCLE_STATUS, TRAY_PART_CYCLE_TOOLTIP,
                        TRAY_PART_HIDE_WINDOW, TRAY_PART_SEND_NOTIFICATION,
                        TRAY_PART_TOGGLE_CHECK_ITEM, TRAY_PART_TOGGLE_CLOSE_POLICY,
                        TRAY_PART_TOGGLE_DYNAMIC_ITEM, TRAY_PART_TOGGLE_HEARTBEAT_STALL,
                        TRAY_PART_TOGGLE_MENU_MODE,
                    };
                    match part {
                        TRAY_PART_CYCLE_TOOLTIP => {
                            self.state.tray.cycle_tooltip();
                            let tip = self.state.tray.tooltip.clone();
                            self.state
                                .tray
                                .push_log(format!("Console: tooltip -> {tip}"));
                            self.state.bump();
                        }
                        TRAY_PART_CYCLE_ICON => {
                            self.state.tray.cycle_icon_mode();
                            let mode_label = self.state.tray.icon_mode.label();
                            self.state
                                .tray
                                .push_log(format!("Console: icon -> {mode_label}"));
                            self.state.bump();
                        }
                        TRAY_PART_CYCLE_STATUS => {
                            self.state.tray.cycle_status();
                            let status_label = self.state.tray.status_label();
                            self.state
                                .tray
                                .push_log(format!("Console: status -> {status_label}"));
                            self.state.bump();
                        }
                        TRAY_PART_TOGGLE_CLOSE_POLICY => {
                            self.state.tray.close_to_tray = !self.state.tray.close_to_tray;
                            let policy = if self.state.tray.close_to_tray {
                                "HideToTray"
                            } else {
                                "ExitOnLastWindow"
                            };
                            self.state
                                .tray
                                .push_log(format!("Console: close_policy -> {policy}"));
                            self.state.bump();
                        }
                        TRAY_PART_TOGGLE_DYNAMIC_ITEM => {
                            self.state.tray.extra_menu_item = !self.state.tray.extra_menu_item;
                            let added = self.state.tray.extra_menu_item;
                            self.state
                                .tray
                                .push_log(format!("Console: dynamic_item -> {added}"));
                            self.state.bump();
                        }
                        TRAY_PART_TOGGLE_CHECK_ITEM => {
                            self.state.tray.menu_checked_option =
                                !self.state.tray.menu_checked_option;
                            let checked = self.state.tray.menu_checked_option;
                            self.state
                                .tray
                                .push_log(format!("Console: check_item -> {checked}"));
                            self.state.bump();
                        }
                        TRAY_PART_SEND_NOTIFICATION => {
                            self.state.tray.pending_notification = true;
                            self.state.bump();
                        }
                        TRAY_PART_TOGGLE_HEARTBEAT_STALL => {
                            self.state.tray.heartbeat_stalled = !self.state.tray.heartbeat_stalled;
                            let stalled = self.state.tray.heartbeat_stalled;
                            self.state
                                .tray
                                .push_log(format!("Console: heartbeat_stalled -> {stalled}"));
                            self.state.bump();
                        }
                        TRAY_PART_HIDE_WINDOW => {
                            self.state.tray.pending_hide_window = true;
                            self.state.bump();
                        }
                        TRAY_PART_TOGGLE_MENU_MODE => {
                            self.state.tray.toggle_menu_presentation_policy();
                            let policy_label = self.state.tray.menu_presentation_policy_label();
                            self.state
                                .tray
                                .push_log(format!("Console: menu_mode -> {policy_label}"));
                            self.state.bump();
                        }
                        _ => {}
                    }
                }
            }
            PageId::Corners => {
                if card == 1 && part == pages::corners::PART_APPLY_GLOBAL {
                    let knobs = PageId::Corners.examples()[1].knobs;
                    let preset_idx =
                        self.state.knob(PageId::Corners, 1, 0, &knobs[0]).round() as usize;
                    let scale_idx =
                        self.state.knob(PageId::Corners, 1, 1, &knobs[1]).round() as usize;
                    let custom_n = unbound_settings::store_corner_settings(
                        self.state.settings_controller.store(),
                    )
                    .custom_n;
                    let next_corner =
                        pages::corners::wall_settings_from_knobs(preset_idx, scale_idx, custom_n);
                    unbound_settings::store_set_corner_preset(
                        self.state.settings_controller.store_mut(),
                        next_corner.preset,
                    );
                    unbound_settings::store_set_corner_radius_scale(
                        self.state.settings_controller.store_mut(),
                        next_corner.radius_scale,
                    );
                    unbound_settings::store_set_corner_custom_n(
                        self.state.settings_controller.store_mut(),
                        next_corner.custom_n,
                    );
                    let _ = self
                        .state
                        .settings_controller
                        .schedule_save_if_dirty(unbound_ui::settings::WriteUrgency::Discrete);
                    self.state.bump();
                }
            }
            PageId::Backdrop => {
                if card == 0 {
                    // 部件编号由后景页定义：材质行 `1..=6`，来源行 `7..=9`。
                    //
                    // 两段互不重叠，材质行按材质种类顺序、来源行按来源顺序排列。
                    if (pages::backdrop::MATERIAL_PART_BASE
                        ..pages::backdrop::MATERIAL_PART_BASE + MaterialKind::ALL.len() as u16)
                        .contains(&part)
                    {
                        let index = (part - pages::backdrop::MATERIAL_PART_BASE) as usize;
                        self.state
                            .set_backdrop_material(MaterialKind::from_index(index));
                    } else if (pages::backdrop::SOURCE_PART_BASE
                        ..pages::backdrop::SOURCE_PART_BASE + BackdropSource::ALL.len() as u16)
                        .contains(&part)
                    {
                        let index = (part - pages::backdrop::SOURCE_PART_BASE) as usize;
                        self.state
                            .set_backdrop_source(BackdropSource::from_index(index));
                    }
                }
            }
            PageId::I18n => {
                if card == 0 {
                    match part {
                        1 => self.state.set_locale(unbound_app::Locale::EnUs),
                        2 => self.state.set_locale(unbound_app::Locale::ZhCn),
                        3 => {
                            self.state.demo.i18n_counter =
                                self.state.demo.i18n_counter.saturating_add(1);
                            self.state.bump();
                        }
                        4 => {
                            self.state.demo.i18n_counter = 0;
                            self.state.bump();
                        }
                        _ => {}
                    }
                }
            }
            PageId::TextRender => {
                if card == 0 {
                    // 折叠标题按钮点击：GROUP_PART_BASE .. GROUP_PART_BASE + 6
                    if (pages::text_render::GROUP_PART_BASE
                        ..pages::text_render::GROUP_PART_BASE
                            + pages::text_render::TextConsoleGroup::ALL.len() as u16)
                        .contains(&part)
                    {
                        let group_index = (part - pages::text_render::GROUP_PART_BASE) as usize;
                        self.state.text_render.toggle_group(group_index);
                        self.state.bump();
                    } else if part == pages::text_render::STATUS_BAR_PART
                        || part == pages::text_render::STATUS_FALLBACK_CELL_PART
                    {
                        self.state.text_render.toggle_fallback_details();
                        self.state.bump();
                    } else if part == pages::text_render::PART_PRESET_WINUI {
                        let caps = unbound_text::TextCapabilities::probe();
                        self.state
                            .text_render
                            .apply_preset(pages::text_render::TextRenderPreset::WinuiNative, &caps);
                        self.labels
                            .cache
                            .apply_settings(&self.state.text_render.settings, None);
                        self.state.text_render.report = self.labels.cache.report();
                        self.state.bump();
                    } else if part == pages::text_render::PART_PRESET_CROSS_PLATFORM {
                        let caps = unbound_text::TextCapabilities::probe();
                        self.state.text_render.apply_preset(
                            pages::text_render::TextRenderPreset::CrossPlatform,
                            &caps,
                        );
                        self.labels
                            .cache
                            .apply_settings(&self.state.text_render.settings, None);
                        self.state.text_render.report = self.labels.cache.report();
                        self.state.bump();
                    } else if part == pages::text_render::PART_PRESET_PIXEL {
                        let caps = unbound_text::TextCapabilities::probe();
                        self.state
                            .text_render
                            .apply_preset(pages::text_render::TextRenderPreset::Pixel, &caps);
                        self.labels
                            .cache
                            .apply_settings(&self.state.text_render.settings, None);
                        self.state.text_render.report = self.labels.cache.report();
                        self.state.bump();
                    } else if part == pages::text_render::PART_PRESET_CUSTOM {
                        self.state.text_render.mark_custom();
                        self.state.text_render.persist();
                        self.state.bump();
                    } else if part == pages::text_render::PART_BACKEND_DW {
                        let caps = unbound_text::TextCapabilities::probe();
                        let res = pages::text_render::resolve_feature(
                            pages::text_render::TextFeatureKey::BackendDirectWrite,
                            &caps,
                            &self.state.text_render.settings,
                        );
                        if !res.disabled {
                            self.state.text_render.settings.raster_backend =
                                unbound_text::RasterBackend::DirectWrite;
                            self.labels
                                .cache
                                .apply_settings(&self.state.text_render.settings, None);
                            self.state.text_render.report = self.labels.cache.report();
                            self.state.text_render.settings.raster_backend =
                                self.state.text_render.report.backend;
                            self.state.bump();
                        }
                    } else if part == pages::text_render::PART_BACKEND_COSMIC {
                        let caps = unbound_text::TextCapabilities::probe();
                        let res = pages::text_render::resolve_feature(
                            pages::text_render::TextFeatureKey::BackendCosmic,
                            &caps,
                            &self.state.text_render.settings,
                        );
                        if !res.disabled {
                            self.state.text_render.settings.raster_backend =
                                unbound_text::RasterBackend::Cosmic;
                            self.labels
                                .cache
                                .apply_settings(&self.state.text_render.settings, None);
                            self.state.text_render.report = self.labels.cache.report();
                            self.state.bump();
                        }
                    } else if part == pages::text_render::FONT_FAMILY_TRIGGER_PART {
                        self.state.text_render.family_dropdown_open =
                            !self.state.text_render.family_dropdown_open;
                        self.state.text_render.weight_dropdown_open = false;
                        self.state.bump();
                    } else if part == pages::text_render::FONT_WEIGHT_TRIGGER_PART {
                        self.state.text_render.weight_dropdown_open =
                            !self.state.text_render.weight_dropdown_open;
                        self.state.text_render.family_dropdown_open = false;
                        self.state.bump();
                    } else if (pages::text_render::FONT_FAMILY_PART_BASE
                        ..pages::text_render::FONT_FAMILY_PART_BASE
                            + pages::text_render::FONT_FAMILY_OPTIONS.len() as u16)
                        .contains(&part)
                    {
                        let index = (part - pages::text_render::FONT_FAMILY_PART_BASE) as usize;
                        let (_, fam) = pages::text_render::FONT_FAMILY_OPTIONS[index];
                        self.state.text_render.set_family(fam.map(str::to_string));
                        self.state.text_render.family_dropdown_open = false;
                        self.state.bump();
                    } else if (pages::text_render::FONT_WEIGHT_PART_BASE
                        ..pages::text_render::FONT_WEIGHT_PART_BASE
                            + pages::text_render::FONT_WEIGHT_OPTIONS.len() as u16)
                        .contains(&part)
                    {
                        let index = (part - pages::text_render::FONT_WEIGHT_PART_BASE) as usize;
                        let (_, weight) = pages::text_render::FONT_WEIGHT_OPTIONS[index];
                        self.state.text_render.set_weight(weight);
                        self.state.text_render.weight_dropdown_open = false;
                        self.state.bump();
                    } else if (pages::text_render::FONT_SIZE_PART_BASE
                        ..pages::text_render::FONT_SIZE_PART_BASE
                            + pages::text_render::FONT_SIZE_OPTIONS.len() as u16)
                        .contains(&part)
                    {
                        let index = (part - pages::text_render::FONT_SIZE_PART_BASE) as usize;
                        let (_, size) = pages::text_render::FONT_SIZE_OPTIONS[index];
                        self.state.text_render.set_size(size);
                        self.state.bump();
                    } else if part == pages::text_render::FONT_ITALIC_PART {
                        self.state.text_render.toggle_italic();
                        self.state.bump();
                    } else if (pages::text_render::PHASE_PART_BASE
                        ..pages::text_render::PHASE_PART_BASE + 3)
                        .contains(&part)
                    {
                        let opt_idx = (part - pages::text_render::PHASE_PART_BASE) as usize;
                        if let Some(opt) = pages::text_render::PHASE_OPTIONS.get(opt_idx) {
                            let caps = unbound_text::TextCapabilities::probe();
                            let res = pages::text_render::resolve_feature(
                                opt.key,
                                &caps,
                                &self.state.text_render.settings,
                            );
                            if !res.disabled {
                                self.state.text_render.settings.phase_mode = opt.mode;
                                self.state.bump();
                            }
                        }
                    } else {
                        match part {
                            pages::text_render::PART_DF_OFF => {
                                self.state.text_render.settings.distance_field =
                                    unbound_text::DistanceFieldMode::Off;
                                self.state.text_render.settings.use_sdf = false;
                                self.state.bump();
                            }
                            pages::text_render::PART_DF_SDF => {
                                self.state.text_render.settings.distance_field =
                                    unbound_text::DistanceFieldMode::Sdf;
                                self.state.text_render.settings.use_sdf = true;
                                self.state.text_render.settings.phase_mode =
                                    unbound_text::PhaseMode::One;
                                self.state.bump();
                            }
                            pages::text_render::PART_DF_MTSDF => {}
                            pages::text_render::PART_COMP_SRGB => {
                                self.state.text_render.settings.blend_space =
                                    unbound_text::BlendSpace::Srgb;
                                self.state.bump();
                            }
                            pages::text_render::PART_COMP_LINEAR => {
                                self.state.text_render.settings.blend_space =
                                    unbound_text::BlendSpace::Linear;
                                self.state.bump();
                            }
                            pages::text_render::PART_COMP_LAYER_DIRECT => {
                                self.state.text_render.settings.layer_mode =
                                    unbound_text::LayerMode::Direct;
                                self.state.bump();
                            }
                            pages::text_render::PART_COMP_LAYER_ISOLATED => {
                                self.state.text_render.settings.layer_mode =
                                    unbound_text::LayerMode::Isolated;
                                self.state.bump();
                            }
                            pages::text_render::PART_SHAPER_COSMIC => {
                                self.state.text_render.settings.shaper =
                                    unbound_text::TextShaper::Cosmic;
                                self.state.bump();
                            }
                            pages::text_render::PART_SHAPER_NATIVE => {
                                // 禁用项，不生效
                            }
                            pages::text_render::PART_LINEBREAK_WORD => {
                                self.state.text_render.settings.line_break =
                                    unbound_text::LineBreakMode::Word;
                                self.state.bump();
                            }
                            pages::text_render::PART_LINEBREAK_ANYWHERE => {
                                self.state.text_render.settings.line_break =
                                    unbound_text::LineBreakMode::Anywhere;
                                self.state.bump();
                            }
                            pages::text_render::PART_LINEBREAK_NONE => {
                                self.state.text_render.settings.line_break =
                                    unbound_text::LineBreakMode::None;
                                self.state.bump();
                            }
                            pages::text_render::PART_BIDI_ON => {
                                self.state.text_render.settings.bidi = true;
                                self.state.bump();
                            }
                            pages::text_render::PART_BIDI_OFF => {
                                self.state.text_render.settings.bidi = false;
                                self.state.bump();
                            }
                            pages::text_render::PART_LIGATURES_ON => {
                                self.state.text_render.settings.ligatures = true;
                                self.state.bump();
                            }
                            pages::text_render::PART_LIGATURES_OFF => {
                                self.state.text_render.settings.ligatures = false;
                                self.state.bump();
                            }
                            pages::text_render::PART_LETTER_SPACING_0 => {
                                self.state.text_render.settings.letter_spacing = 0.0;
                                self.state.bump();
                            }
                            pages::text_render::PART_LETTER_SPACING_1 => {
                                self.state.text_render.settings.letter_spacing = 1.0;
                                self.state.bump();
                            }
                            pages::text_render::PART_LETTER_SPACING_2 => {
                                self.state.text_render.settings.letter_spacing = 2.0;
                                self.state.bump();
                            }
                            pages::text_render::PART_LINE_HEIGHT_AUTO => {
                                self.state.text_render.settings.line_height = 0.0;
                                self.state.bump();
                            }
                            pages::text_render::PART_LINE_HEIGHT_20 => {
                                self.state.text_render.settings.line_height = 20.0;
                                self.state.bump();
                            }
                            pages::text_render::PART_LINE_HEIGHT_28 => {
                                self.state.text_render.settings.line_height = 28.0;
                                self.state.bump();
                            }
                            pages::text_render::PART_EMOJI_PRES_COLOR => {
                                let caps = unbound_text::TextCapabilities::probe();
                                let res = pages::text_render::resolve_feature(
                                    pages::text_render::TextFeatureKey::EmojiPresentationColor,
                                    &caps,
                                    &self.state.text_render.settings,
                                );
                                if !res.disabled {
                                    self.state.text_render.settings.emoji_presentation =
                                        unbound_text::EmojiPresentation::Color;
                                    self.labels
                                        .cache
                                        .apply_settings(&self.state.text_render.settings, None);
                                    self.state.text_render.report = self.labels.cache.report();
                                    self.state.bump();
                                }
                            }
                            pages::text_render::PART_EMOJI_PRES_MONO => {
                                self.state.text_render.settings.emoji_presentation =
                                    unbound_text::EmojiPresentation::Mono;
                                self.labels
                                    .cache
                                    .apply_settings(&self.state.text_render.settings, None);
                                self.state.text_render.report = self.labels.cache.report();
                                self.state.bump();
                            }
                            pages::text_render::PART_EMOJI_BACKEND_FOLLOW => {
                                self.state.text_render.settings.emoji_backend =
                                    unbound_text::EmojiBackend::Follow;
                                self.labels
                                    .cache
                                    .apply_settings(&self.state.text_render.settings, None);
                                self.state.text_render.report = self.labels.cache.report();
                                self.state.bump();
                            }
                            pages::text_render::PART_EMOJI_BACKEND_DW => {
                                let caps = unbound_text::TextCapabilities::probe();
                                let res = pages::text_render::resolve_feature(
                                    pages::text_render::TextFeatureKey::EmojiBackendDirectWrite,
                                    &caps,
                                    &self.state.text_render.settings,
                                );
                                if !res.disabled {
                                    self.state.text_render.settings.emoji_backend =
                                        unbound_text::EmojiBackend::DirectWrite;
                                    self.labels
                                        .cache
                                        .apply_settings(&self.state.text_render.settings, None);
                                    self.state.text_render.report = self.labels.cache.report();
                                    self.state.bump();
                                }
                            }
                            pages::text_render::PART_EMOJI_BACKEND_COSMIC => {
                                self.state.text_render.settings.emoji_backend =
                                    unbound_text::EmojiBackend::Cosmic;
                                self.labels
                                    .cache
                                    .apply_settings(&self.state.text_render.settings, None);
                                self.state.text_render.report = self.labels.cache.report();
                                self.state.bump();
                            }
                            pages::text_render::PART_EMOJI_SOURCE_SYSTEM => {
                                self.state.text_render.settings.emoji_source =
                                    unbound_text::EmojiSource::System;
                                self.state.bump();
                            }
                            pages::text_render::PART_EMOJI_SOURCE_BUILTIN
                            | pages::text_render::PART_EMOJI_SOURCE_GRID => {
                                // 禁用项，不生效
                            }
                            _ => {}
                        }
                    }

                    // 若改动的不是预设按钮和折叠标题/状态栏，确保标记为自定义并持久化
                    let is_preset_or_meta = matches!(
                        part,
                        pages::text_render::STATUS_BAR_PART
                            | pages::text_render::PART_PRESET_WINUI
                            | pages::text_render::PART_PRESET_CROSS_PLATFORM
                            | pages::text_render::PART_PRESET_PIXEL
                            | pages::text_render::PART_PRESET_CUSTOM
                    ) || (pages::text_render::GROUP_PART_BASE
                        ..pages::text_render::GROUP_PART_BASE
                            + pages::text_render::TextConsoleGroup::ALL.len() as u16)
                        .contains(&part);
                    if !is_preset_or_meta {
                        self.state.text_render.mark_custom();
                        self.state.text_render.persist();
                    }
                }
            }
            _ => {
                let _ = position;
            }
        }
    }

    fn finish_drag(&mut self, position: Vec2) {
        self.scroll_drag = None;
        self.list_scroll_drag = None;
        self.parity_list_scroll_drag = None;
        if let Some(start) = self.state.demo.marquee.map(|(start, _)| start) {
            let marquee = Rect::from_points(start, position);
            for index in 0..12u16 {
                if let Some(candidate) = demo_rect(self, PageId::Marquee, 0, 10 + index) {
                    if marquee.contains_point(candidate.center()) {
                        self.state.demo.selected_nodes[index as usize] = true;
                    }
                }
            }
            self.state.demo.marquee = None;
            self.state.bump();
        }
        if let Some(index) = self.state.demo.drag_active {
            let target_card = (1..=4u16)
                .filter_map(|part| {
                    demo_rect(self, PageId::DragDrop, 0, part).map(|rect| (part as usize - 1, rect))
                })
                .min_by(|(_, a), (_, b)| {
                    let da = (a.center() - position).length_squared();
                    let db = (b.center() - position).length_squared();
                    da.total_cmp(&db)
                })
                .map_or(index, |(card_id, _)| card_id);
            let mut order = self.state.demo.drag_order.clone();
            let target_slot = order
                .iter()
                .position(|&value| value == target_card)
                .unwrap_or(index);
            if let Some(from) = order.iter().position(|value| *value == index) {
                let card = order.remove(from);
                let slot = target_slot.min(order.len());
                order.insert(slot, card);
                self.state.demo.drag_order = order;
            }
            self.state.demo.drag_active = None;
            self.state.demo.drag_position = None;
            self.state.bump();
        }
        if self.state.demo.panel_stack.stack.drag.is_pending()
            || self.state.demo.panel_stack.stack.drag.is_dragging()
        {
            let items = self.state.demo.panel_stack.items.clone();
            let now_ms = self.clock_ms();
            let outcome = self
                .state
                .demo
                .panel_stack
                .stack
                .finish_header_pointer_up_at(&items, now_ms);
            match outcome {
                unbound_widgets::panel_stack::PanelStackPointerOutcome::Toggled { panel_id } => {
                    self.state.demo.panel_stack.last_action = format!("Toggled '{panel_id}'");
                }
                unbound_widgets::panel_stack::PanelStackPointerOutcome::SoloOrInverted {
                    panel_id,
                } => {
                    self.state.demo.panel_stack.last_action =
                        format!("Alt+Click Solo/Invert '{panel_id}'");
                    let excl = self.state.demo.panel_stack.stack.exclusive_mode;
                    self.state.set_knob(
                        PageId::DragDrop,
                        pages::layout::PANEL_STACK_CARD as usize,
                        2,
                        if excl { 1.0 } else { 0.0 },
                    );
                }
                unbound_widgets::panel_stack::PanelStackPointerOutcome::Dropped {
                    source_id,
                    reordered,
                } => {
                    self.state.demo.panel_stack.last_action = if reordered {
                        format!("Reordered '{source_id}'")
                    } else {
                        format!("Drag ended '{source_id}' (unchanged)")
                    };
                }
                unbound_widgets::panel_stack::PanelStackPointerOutcome::None => {}
            }
            self.state.bump();
        }
    }

    fn update_range(&mut self, node: u64, position: Vec2) {
        let Some(zone) = self.ranges.iter().find(|zone| zone.node == node).copied() else {
            return;
        };
        // 从指针位置到数值的映射属于控件本身，而非外壳：同一条规则负责绘制并移动滑块。
        //
        //
        let desc = unbound_widgets::slider::SliderDesc::new(
            zone.rect, "Slider", zone.min, zone.min, zone.max,
        )
        .with_step(zone.step);
        let value = unbound_widgets::slider::value_from_pointer(position, &desc);
        match target::decode(node) {
            Some(Target::Knob(page, card, knob)) => {
                let page_id = PageId::from_index(page as usize);
                self.state
                    .set_knob(page_id, card as usize, knob as usize, value);
                if page_id == PageId::Backdrop && card == 0 && knob == 0 {
                    self.state.set_backdrop_strength(value / 100.0);
                    self.sync_backdrop_plan();
                }
                if page_id == PageId::Corners && card == 0 && knob == 1 {
                    self.state.set_knob(PageId::Corners, 0, 0, 5.0);
                }
                if page_id == PageId::Springs && card == 0 && knob <= 1 {
                    if knob == 0 {
                        self.state.demo.spring.stiffness = value.max(1.0);
                    } else {
                        self.state.demo.spring.damping = value.max(0.1);
                    }
                }
            }
            Some(Target::Demo(page, _, part))
                if page as usize == PageId::Sliders.index() && (1..=3).contains(&part) =>
            {
                self.state.demo.sliders[part as usize - 1] = value;
                self.state.bump();
            }
            Some(Target::Demo(page, card, _)) if page as usize == PageId::Components.index() => {
                if let Some(example) = PageId::Components.examples().get(card as usize) {
                    if let pages::DemoKind::Component { id } = example.demo {
                        self.state.sandbox.slider_values.insert(id as u8, value);
                        self.state.bump();
                    }
                }
            }
            _ => {}
        }
    }

    fn list_total(&self, card: usize) -> usize {
        let spec = PageId::ListView.examples()[card].knobs[0];
        match self.state.knob(PageId::ListView, card, 0, &spec) as usize {
            0 => 1_000,
            1 => 10_000,
            _ => 100_000,
        }
    }

    fn list_row_height(&self, card: usize) -> f32 {
        if card != 0 {
            return 32.0;
        }
        let spec = PageId::ListView.examples()[card].knobs[1];
        self.state
            .knob(PageId::ListView, card, 1, &spec)
            .clamp(24.0, 48.0)
    }

    /// 卡片的虚拟列表滚动条几何信息，根据已注册的轨道热区重建，
    /// 使拖拽与绘制内容保持同步。
    fn list_scrollbar(&self, card: usize) -> Option<Scrollbar> {
        let track = demo_rect(self, PageId::ListView, card as u8, 200)?;
        let viewport_h = track.size.y + 8.0;
        let row = self.list_row_height(card);
        let content_h = self.list_total(card) as f32 * row;
        let max_scroll = (content_h - viewport_h).max(0.0);
        if max_scroll <= 1.0 {
            return None;
        }
        let thumb_h = (viewport_h * viewport_h / content_h)
            .max(18.0)
            .min(track.size.y);
        Some(Scrollbar {
            track,
            thumb_h,
            max_scroll,
        })
    }

    /// 供无头校验器使用的仅布局帧。
    #[must_use]
    pub fn frame(&self) -> Frame {
        let mut builder = FrameBuilder::new(self.layout.viewport);
        builder.open(
            NodeKind::Container,
            self.layout.viewport,
            "Unbound UI Gallery",
        );
        // 标题栏。
        builder.open(NodeKind::Container, self.layout.top_bar, "TitleBar");
        builder.open(
            interactive_rect(self.layout.nav_toggle),
            self.layout.nav_toggle,
            "Button \"Toggle navigation\"",
        );
        builder.close();
        let right_bound = if self.layout.lang.size.x > 0.0 {
            self.layout.lang.origin.x
        } else if self.layout.theme.size.x > 0.0 {
            self.layout.theme.origin.x
        } else {
            self.layout.zoom.origin.x
        };
        if right_bound > 292.0 {
            text_node(
                &mut builder,
                Rect::new(52.0, 14.0, 190.0, 28.0),
                "Unbound UI Gallery",
            );
        }
        if self.layout.search.size.x > 100.0 {
            builder.open(
                interactive_rect(self.layout.search),
                self.layout.search,
                "SearchBox \"Search controls\"",
            );
            builder.close();
        }
        bundle_controls(&mut builder, &self.layout);
        builder.close();

        // 侧边栏顶部独立视图切换器（展开态下绘制于 `NavigationView` 顶部槽位）。
        if let Some(switcher_bar) = sidebar_switcher_bar_rect(
            self.layout.top_bar,
            &self.nav_layout,
            self.nav_view.is_pane_open,
            self.state.active_page,
        ) {
            builder.open(NodeKind::Container, switcher_bar, "SidebarGroupingSwitcher");
            builder.close();
        }

        // 导航窗格（由 `NavigationView` 布局结果驱动）。
        let nav_rect = self
            .nav_layout
            .overlay_rect
            .unwrap_or(self.nav_layout.pane_rect);
        if nav_rect.size.x > 0.0 && nav_rect.size.y > 0.0 {
            builder.open(NodeKind::Container, nav_rect, "NavigationView");
            builder.set_clip(nav_rect);
            builder.set_scrollable(true);
            for row in &self.nav_layout.rows {
                let (label, clip_bounds) = match &row.kind {
                    NavigationViewRowKind::Item { item, .. } => (
                        format!("Navigation \"{}\"", item.content),
                        self.nav_layout.menu_viewport_rect.intersect(&nav_rect),
                    ),
                    NavigationViewRowKind::FooterItem { item } => (
                        format!("Navigation \"{}\"", item.content),
                        self.nav_layout.footer_rect.intersect(&nav_rect),
                    ),
                    NavigationViewRowKind::Settings => (
                        "Navigation \"Settings\"".to_string(),
                        self.nav_layout.footer_rect.intersect(&nav_rect),
                    ),
                    NavigationViewRowKind::Header { .. }
                    | NavigationViewRowKind::Separator { .. } => continue,
                };
                let visible = row.rect.intersect(&clip_bounds);
                if visible.size.y >= 24.0 && visible.size.x >= 24.0 {
                    builder.open(interactive_rect(visible), visible, &label);
                    builder.close();
                }
            }
            builder.close();
        }

        // 页面内容。
        builder.open(NodeKind::Container, self.layout.content, "Page");
        builder.set_clip(self.layout.content);
        builder.set_scrollable(true);
        if let Some(page) = &self.page_layout {
            let info = page.page.localized_info(self.state.locale);
            text_node(
                &mut builder,
                Rect::new(
                    page.header.origin.x,
                    page.header.origin.y,
                    page.header.size.x.min(600.0),
                    34.0,
                ),
                info.title,
            );
            text_node(
                &mut builder,
                Rect::new(
                    page.header.origin.x,
                    page.header.origin.y + 38.0,
                    page.header.size.x.min(720.0),
                    40.0,
                ),
                info.description,
            );
            let content_rect = self.layout.content;
            let visible = |rect: Rect| {
                let clipped = rect.intersect(&content_rect);
                clipped.size.x >= 24.0 && clipped.size.y >= 24.0
            };
            for card in &page.cards {
                if !card.rect.intersects(&content_rect) {
                    continue;
                }
                builder.open(NodeKind::Container, card.rect, "ExampleCard");
                builder.set_clip(card.rect);
                if visible(card.stage) {
                    builder.open(NodeKind::Container, card.stage, "LiveStage");
                    builder.set_clip(card.stage);
                    builder.open(interactive_rect(card.stage), card.stage, "Live preview");
                    builder.close();
                    builder.close();
                }
                if !card.knob_rows.is_empty() {
                    builder.open(NodeKind::Container, card.knobs, "Options");
                    for row in &card.knob_rows {
                        if let Some(label) = row.label {
                            if visible(label) {
                                text_node(&mut builder, label, "Property label");
                            }
                        }
                        if visible(row.control) {
                            builder.open(
                                interactive_rect(row.control),
                                row.control,
                                "Property control",
                            );
                            builder.close();
                        }
                    }
                    builder.close();
                }
                if visible(card.code_bar) {
                    builder.open(
                        interactive_rect(card.code_bar),
                        card.code_bar,
                        "Button \"Code and accessibility\"",
                    );
                    builder.close();
                }
                if let Some(panel) = card.code_panel {
                    if visible(panel) {
                        text_node(&mut builder, panel, "Source code");
                    }
                }
                builder.close();
            }
        }
        builder.close();

        // 传送门（Portals）。
        if self.state.search.open {
            if let Some(overlay) = self.search_overlay_bounds {
                builder.open(NodeKind::Portal, overlay, "Command palette");
                builder.set_overlays_siblings(true);
                let row = Rect::new(
                    overlay.origin.x + SEARCH_BOX_POPUP_PADDING,
                    overlay.origin.y + SEARCH_BOX_POPUP_PADDING,
                    (overlay.size.x - SEARCH_BOX_POPUP_PADDING * 2.0).max(0.0),
                    32.0,
                );
                builder.open(interactive_rect(row), row, "Search result");
                builder.close();
                builder.close();
            }
        }
        if self.state.demo.dropdown_open || self.state.demo.modal_open {
            let overlay = self
                .page_layout
                .as_ref()
                .and_then(|page| page.cards.first())
                .map_or(self.layout.content, |card| card.stage);
            builder.open(NodeKind::Portal, overlay, "Overlay");
            builder.set_overlays_siblings(true);
            builder.open(
                interactive_rect(overlay.inflate(-24.0)),
                overlay.inflate(-24.0),
                "Overlay action",
            );
            builder.close();
            builder.close();
        }
        if self.state.lang_dropdown_open && self.layout.lang.size.x >= 24.0 {
            let items = unbound_app::Locale::ALL.len();
            let menu = dropdown_panel_rect(
                self.layout.lang,
                LANG_MENU_WIDTH,
                items,
                self.layout.viewport,
            );
            builder.open(NodeKind::Portal, menu, "Language menu");
            builder.set_overlays_siblings(true);
            for idx in 0..items {
                let row = Rect::new(
                    menu.origin.x + 4.0,
                    menu.origin.y + 4.0 + idx as f32 * widgets::MENU_ROW_HEIGHT,
                    menu.size.x - 8.0,
                    widgets::MENU_ROW_HEIGHT,
                );
                builder.open(interactive_rect(row), row, "Language option");
                builder.close();
            }
            builder.close();
        }
        if self.state.zoom_dropdown_open && self.layout.zoom.size.x >= 24.0 {
            let items = ZOOM_STEPS.len();
            let menu = dropdown_panel_rect(
                self.layout.zoom,
                ZOOM_MENU_WIDTH,
                items,
                self.layout.viewport,
            );
            builder.open(NodeKind::Portal, menu, "Scale menu");
            builder.set_overlays_siblings(true);
            for idx in 0..items {
                let row = Rect::new(
                    menu.origin.x + 4.0,
                    menu.origin.y + 4.0 + idx as f32 * widgets::MENU_ROW_HEIGHT,
                    menu.size.x - 8.0,
                    widgets::MENU_ROW_HEIGHT,
                );
                builder.open(interactive_rect(row), row, "Scale option");
                builder.close();
            }
            builder.close();
        }
        if self.state.show_hud {
            if let Some(rect) = hud_rect(&self.layout) {
                builder.open(NodeKind::Portal, rect, "Stats HUD");
                builder.set_overlays_siblings(true);
                let (foreground, background) = hud_colors(crate::theme::is_dark(self.state.theme));
                let hud_text = |builder: &mut FrameBuilder, rect: Rect, text: &str| {
                    text_node(builder, rect, text);
                    builder.set_text_colors(foreground, background);
                };
                hud_text(
                    &mut builder,
                    Rect::new(
                        rect.origin.x + 12.0,
                        rect.origin.y + 8.0,
                        rect.size.x - 24.0,
                        14.0,
                    ),
                    "Live frame",
                );
                for index in 0..6 {
                    hud_text(
                        &mut builder,
                        Rect::new(
                            rect.origin.x + 12.0,
                            rect.origin.y + 26.0 + index as f32 * 15.0,
                            rect.size.x - 24.0,
                            14.0,
                        ),
                        "HUD metric",
                    );
                }
                builder.close();
            }
        }
        builder.close();
        builder.build()
    }
}

fn knob_spec(page: u8, card: u8, knob: u8) -> Option<KnobSpec> {
    PageId::from_index(page as usize)
        .examples()
        .get(card as usize)
        .and_then(|example| example.knobs.get(knob as usize))
        .copied()
}

fn interactive_rect(_rect: Rect) -> NodeKind {
    NodeKind::Interactive {
        min_size: NodeKind::DEFAULT_MIN_SIZE,
        occluded: false,
    }
}

fn text_node(builder: &mut FrameBuilder, rect: Rect, text: &str) {
    builder.open(
        NodeKind::Text {
            ink: rect,
            ellipsis: true,
        },
        rect,
        &format!("Text \"{text}\""),
    );
    builder.close();
}

fn bundle_controls(builder: &mut FrameBuilder, layout: &ShellLayout) {
    for (rect, label) in [
        (layout.lang, "Language selector"),
        (layout.theme, "Theme selector"),
        (layout.zoom, "Zoom selector"),
        (layout.snap, "Button \"Pixel Snap\""),
        (layout.hud, "Button \"Toggle live FPS HUD overlay\""),
        (layout.window_minimize, "Button \"Minimise window\""),
        (layout.window_maximize, "Button \"Maximise window\""),
        (layout.window_close, "Button \"Close window\""),
    ] {
        if rect.size.x >= 24.0 {
            builder.open(interactive_rect(rect), rect, label);
            builder.close();
        }
    }
}

fn demo_rect(app: &GalleryApp, page: PageId, card: u8, part: u16) -> Option<Rect> {
    let node = target::id(Target::Demo(page.index() as u8, card, part));
    node_rect_from_regions(app, node)
}

fn node_rect_from_regions(app: &GalleryApp, node: u64) -> Option<Rect> {
    app.regions
        .iter()
        .find(|region| region.node == node)
        .map(|region| region.bounds)
}

// ---------------------------------------------------------------------------
// 布局
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 绘制
// ---------------------------------------------------------------------------

fn draw_background(
    canvas: &mut Canvas<'_>,
    layout: &ShellLayout,
    mica_visible: bool,
    bg: &unbound_theme::BackgroundSettings,
) {
    let palette = *canvas.palette;
    // `Token::NONE` 是引擎保留的透明槽位：云母或实时动效可见时让根背景完全透明，
    // 底层材质或 GPU LiveMotion Pass 才能从最底层透出。
    let fill = if mica_visible {
        unbound_theme::Token::NONE.raw()
    } else {
        palette.background
    };
    canvas.rect(layout.viewport, 0.0, fill, 0, 0.0, 0.0);

    // 纯色背景模式：在底层材质之上按独立不透明度叠加自定义纯色。
    if bg.mode == unbound_theme::BackgroundMode::SolidColor {
        let opacity = bg.clamped_opacity();
        if opacity > 0.001 {
            let rgb = bg.solid_color & 0x00FF_FFFF;
            let rgba = [
                ((rgb >> 16) & 0xFF) as u8,
                ((rgb >> 8) & 0xFF) as u8,
                (rgb & 0xFF) as u8,
                255,
            ];
            let prim = unbound_gpu::GpuPrimitiveInstance {
                local_pos: [layout.viewport.origin.x, layout.viewport.origin.y],
                size: [layout.viewport.size.x, layout.viewport.size.y],
                fill_token_or_uv: u32::from(unbound_theme::Token::NONE.raw()),
                border_token_or_tex: u32::from(unbound_theme::Token::NONE.raw()),
                prim_type_and_flags: unbound_gpu::GpuPrimitiveInstance::pack_type(
                    unbound_gpu::PrimType::RoundedRect,
                    unbound_gpu::BlendMode::Normal,
                    unbound_gpu::PrimFlags::with_sub(
                        unbound_gpu::SubElement::Background,
                        unbound_gpu::PrimFlags::GRADIENT_LINEAR,
                    )
                    .bits(),
                ),
                extra_payload_idx: 0,
                z_and_opacity: unbound_gpu::GpuPrimitiveInstance::pack_z_opacity(
                    canvas.z(),
                    opacity,
                ),
                ..Default::default()
            };
            let slice = WidgetOutput {
                primitives: vec![prim],
                payloads: vec![unbound_gpu::GpuPayload::gradient_linear_rgba(
                    [0.0, 0.0],
                    [1.0, 1.0],
                    rgba,
                    rgba,
                    1.0,
                )],
                ..Default::default()
            };
            canvas.control_output(0, &slice);
        }
    }

    // 图片背景模式：通过统一解析入口支持 `FollowDesktop` 与 `Custom`，
    // 跟随桌面采用后台一次性非阻塞探测，无可用壁纸时平滑回退且不覆盖用户自定义路径。
    if bg.mode == unbound_theme::BackgroundMode::Picture {
        let _effective_path = unbound_app::resolve_background_picture_path(bg, || {
            poll_showcase_desktop_wallpaper_path()
        });
    }
}

/// 后台一次性非阻塞探测系统桌面壁纸路径（避免在绘制回调中同步拉起子进程）。
fn poll_showcase_desktop_wallpaper_path() -> Option<std::path::PathBuf> {
    use std::sync::{Mutex, OnceLock, mpsc};
    enum ProbeState {
        Pending(mpsc::Receiver<Option<std::path::PathBuf>>),
        Done(Option<std::path::PathBuf>),
    }
    static PROBE: OnceLock<Mutex<ProbeState>> = OnceLock::new();
    let mutex = PROBE.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("showcase-wallpaper-probe".to_owned())
            .spawn(move || {
                let _ = tx.send(unbound_platform::resolve_desktop_wallpaper_path());
            });
        Mutex::new(ProbeState::Pending(rx))
    });
    let mut guard = mutex.lock().ok()?;
    match &*guard {
        ProbeState::Done(path) => path.clone(),
        ProbeState::Pending(rx) => match rx.try_recv() {
            Ok(path) => {
                *guard = ProbeState::Done(path.clone());
                path
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                *guard = ProbeState::Done(None);
                None
            }
        },
    }
}

fn dropdown_panel_rect(anchor: Rect, width: f32, count: usize, viewport: Rect) -> Rect {
    let row_h = widgets::MENU_ROW_HEIGHT;
    let menu_w = width.max(anchor.size.x);
    let menu_h = count as f32 * row_h + 8.0;
    let x = (anchor.max().x - menu_w)
        .max(8.0)
        .min(viewport.max().x - menu_w - 8.0);
    let y = anchor.max().y + 6.0;
    Rect::new(x, y, menu_w, menu_h)
}

const TOP_BAR_TITLE_X: f32 = 88.0;
const TOP_BAR_TITLE_CRUMB_GAP: f32 = 8.0;
const TOP_BAR_CRUMB_SEP_WIDTH: f32 = 14.0;
const TOP_BAR_CRUMB_RIGHT_MARGIN: f32 = 16.0;
const TOP_BAR_MIN_CRUMB_WIDTH: f32 = 96.0;

/// 计算顶栏应用标题与流式面包屑的非重叠矩形，窄/中视口下自动隐藏面包屑。
#[must_use]
pub fn compute_top_bar_breadcrumb_rects(
    title_w: f32,
    right_bound: f32,
    wide: bool,
    has_breadcrumb: bool,
) -> (Option<Rect>, Option<(Rect, Rect)>) {
    let available_title_w = (right_bound - TOP_BAR_TITLE_X - TOP_BAR_CRUMB_RIGHT_MARGIN).max(0.0);
    if available_title_w <= 24.0 {
        return (None, None);
    }
    let clamped_title_w = title_w.max(0.0).min(available_title_w);
    let title_rect = Rect::new(TOP_BAR_TITLE_X, 12.0, clamped_title_w, 32.0);
    if !wide || !has_breadcrumb {
        return (Some(title_rect), None);
    }
    let sep_x = title_rect.max().x + TOP_BAR_TITLE_CRUMB_GAP;
    let sep_rect = Rect::new(sep_x, 12.0, TOP_BAR_CRUMB_SEP_WIDTH, 32.0);
    let crumb_x = sep_rect.max().x + TOP_BAR_TITLE_CRUMB_GAP;
    let crumb_w = (right_bound - TOP_BAR_CRUMB_RIGHT_MARGIN - crumb_x).max(0.0);
    if crumb_w < TOP_BAR_MIN_CRUMB_WIDTH {
        return (Some(title_rect), None);
    }
    let crumb_rect = Rect::new(crumb_x, 12.0, crumb_w, 32.0);
    (Some(title_rect), Some((sep_rect, crumb_rect)))
}

fn draw_top_bar(
    canvas: &mut Canvas<'_>,
    state: &mut GalleryState,
    layout: &ShellLayout,
    search_desc: &SearchBoxDesc,
    window_maximized: bool,
    nav_sync: NavigationViewTitleBarSync,
    atlas_clock: u64,
) -> WidgetOutput {
    let palette = *canvas.palette;
    canvas.rect(layout.top_bar, 0.0, palette.header_bg, 0, 0.0, 0.0);
    canvas.divider(0.0, layout.top_bar.max().y - 1.0, layout.top_bar.size.x);

    let on_settings = state.active_page == PageId::Settings;
    if on_settings || nav_sync.is_pane_toggle_button_visible {
        let (toggle_icon, toggle_label, toggle_active) = if on_settings {
            (Icon::Back, state.t("a11y.back_from_settings"), false)
        } else {
            (
                Icon::Menu,
                state.t("a11y.toggle_nav"),
                !nav_sync.is_pane_open,
            )
        };
        widgets::icon_button(
            canvas,
            target::id(Target::NavToggle),
            layout.nav_toggle,
            toggle_icon,
            toggle_label,
            toggle_active,
        );
    }

    let logo = Rect::new(52.0, 14.0, 28.0, 28.0);
    widgets::brand_badge(canvas, logo, "U");
    // 右侧工具区最左边界：按 搜索框 -> 语言 -> 主题 -> 缩放 顺序回退，防止任何视口下撞车。
    let right_bound = if layout.search.size.x > 0.0 {
        layout.search.origin.x
    } else if layout.lang.size.x > 0.0 {
        layout.lang.origin.x
    } else if layout.theme.size.x > 0.0 {
        layout.theme.origin.x
    } else {
        layout.zoom.origin.x
    };
    let app_title = state.t("app.title");
    let measured_title_w = canvas.labels.measure(app_title, 13.5).x;
    let has_breadcrumb = state.active_page != PageId::Home;
    let (title_rect, crumb_pair) = compute_top_bar_breadcrumb_rects(
        measured_title_w,
        right_bound,
        layout.wide,
        has_breadcrumb,
    );
    if let Some(rect) = title_rect {
        canvas.text(
            app_title,
            rect,
            13.5,
            palette.text,
            AlignX::Start,
            AlignY::Center,
        );
    }

    if let Some((sep_rect, crumb_rect)) = crumb_pair {
        canvas.text(
            "/",
            sep_rect,
            12.0,
            palette.text_muted,
            AlignX::Center,
            AlignY::Center,
        );
        let info = state.active_page.localized_info(state.locale);
        if matches!(state.active_page, PageId::Settings | PageId::Telemetry) {
            widgets::breadcrumb(canvas, crumb_rect, &[info.short]);
        } else {
            let category = state.active_page.category().localized_label(state.locale);
            if category == info.short {
                widgets::breadcrumb(canvas, crumb_rect, &[info.short]);
            } else {
                widgets::breadcrumb(canvas, crumb_rect, &[category, info.short]);
            }
        }
    }

    let search_output = if layout.search.size.x > 0.0 {
        emit_showcase_search_box(canvas, state, search_desc, layout.viewport, atlas_clock)
    } else {
        WidgetOutput::default()
    };

    // 语言下拉选择控件（默认 English，支持切换简体中文）。
    if layout.lang.size.x >= 24.0 {
        let lang_label = if layout.compact {
            state.locale.short_label()
        } else {
            state.locale.native_name()
        };
        widgets::select_trigger(
            canvas,
            target::id(Target::LangMenu),
            layout.lang,
            lang_label,
            state.t("a11y.lang_selector"),
            state.lang_dropdown_open,
        );
    }

    // 四态明暗主题切换：宽屏与窄屏统一复用 32px ThemeModeToggle 图标按钮，与顶栏 32px 宽度预算严格对齐。
    if layout.theme.size.x >= 24.0 {
        let theme_node = target::id(Target::Theme(0));
        let control = canvas.control_state(theme_node, false, false);
        let pref = pages::settings::current_theme_preference(state);
        let resolved_kind = unbound_settings::store_effective_theme_kind(
            state.settings_controller.store(),
            state.system_dark,
        );
        let desc = ThemeModeToggleDesc::new(pref, resolved_kind)
            .with_include_high_contrast(true)
            .with_state(control)
            .with_size(layout.theme.size.y)
            .with_show_label(false);
        let output = emit_theme_mode_toggle(theme_node, &desc, layout.theme, None);
        canvas.control_output(theme_node, &output);
    }

    // 窗口/界面大小缩放下拉选择控件（替代原先占地方的 4 段式胶囊）。
    if layout.zoom.size.x >= 24.0 {
        let zoom_labels = ["100%", "125%", "150%", "200%"];
        let zoom_label = zoom_labels.get(state.zoom_step).copied().unwrap_or("100%");
        widgets::select_trigger(
            canvas,
            target::id(Target::ZoomMenu),
            layout.zoom,
            zoom_label,
            state.t("a11y.zoom_selector"),
            state.zoom_dropdown_open,
        );
    }

    widgets::icon_button(
        canvas,
        target::id(Target::Snap),
        layout.snap,
        Icon::Snap,
        state.t("a11y.pixel_snap"),
        state.pixel_snap,
    );
    widgets::icon_button(
        canvas,
        target::id(Target::Hud),
        layout.hud,
        Icon::Chart,
        state.t("a11y.hud"),
        state.show_hud,
    );
    widgets::icon_button(
        canvas,
        target::id(Target::DevTools),
        layout.devtools,
        Icon::Layers,
        "UI DevTools",
        state.show_devtools,
    );

    // 客户端窗口按钮（ADR-0029 独立 WindowCaptionButtons 发射器）。
    draw_window_controls(canvas, state, layout, window_maximized, atlas_clock);
    search_output
}

fn draw_top_bar_dropdowns(canvas: &mut Canvas<'_>, state: &GalleryState, layout: &ShellLayout) {
    if state.lang_dropdown_open && layout.lang.size.x >= 24.0 {
        let options = [
            ("English (en-US)", Target::Lang(0)),
            ("简体中文 (zh-CN)", Target::Lang(1)),
        ];
        let panel =
            dropdown_panel_rect(layout.lang, LANG_MENU_WIDTH, options.len(), layout.viewport);
        widgets::dropdown_menu(canvas, panel, &options, state.locale.index());
    }
    if state.zoom_dropdown_open && layout.zoom.size.x >= 24.0 {
        let options = [
            ("100% (1.0×)", Target::Zoom(0)),
            ("125% (1.25×)", Target::Zoom(1)),
            ("150% (1.5×)", Target::Zoom(2)),
            ("200% (2.0×)", Target::Zoom(3)),
        ];
        let panel =
            dropdown_panel_rect(layout.zoom, ZOOM_MENU_WIDTH, options.len(), layout.viewport);
        widgets::dropdown_menu(canvas, panel, &options, state.zoom_step);
    }
}

/// 编辑器上下文菜单的绘制载荷：描述符与当前键盘高亮项。
type EditorMenuPaint = (unbound_widgets::menu::MenuDesc, Option<usize>);

/// 在 Portal 层级绘制编辑器上下文菜单。
///
/// 每个可操作行都会注册命中区域与 `MenuItem` 语义节点，使指针点击与
/// `Up`/`Down`/`Enter` 键盘导航复用同一份几何。
/// 使用 `Canvas::labels` 精确测宽并对超长单行文本做尾端省略（`…`）。
fn ellipsize_menu_label(
    labels: &mut crate::gallery::Labels,
    text: &str,
    size: f32,
    max_w: f32,
) -> String {
    if !max_w.is_finite() || max_w <= 0.0 || text.is_empty() {
        return String::new();
    }
    if labels.metrics(text, size).width <= max_w {
        return text.to_owned();
    }
    if labels.metrics("…", size).width > max_w {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if labels.metrics(&candidate, size).width <= max_w {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut out: String = chars[..low].iter().collect();
    out.push('…');
    out
}

fn draw_editor_menu(
    canvas: &mut Canvas<'_>,
    paint: Option<&EditorMenuPaint>,
    footer_popover: &mut unbound_widgets::NestedHoverPopoverState,
) {
    use unbound_input::KeyDisplayDialect;
    use unbound_widgets::kbd::{KbdSize, KbdVariant};
    use unbound_widgets::menu::{
        MENU_PANEL_PADDING, MenuItemRenderRow, MenuState, arbitrate_row_shortcut_aligned,
        emit_menu_with_rows, measure_shortcut_column_width, menu_item_node,
    };
    use unbound_widgets::shortcut_hint::{ShortcutHintDesc, emit_shortcut_hint_with_shaper};

    let Some((desc, highlighted)) = paint else {
        return;
    };
    let highlighted = *highlighted;
    let row_z = desc.z.saturating_add(1);
    let dialect = KeyDisplayDialect::host_default();
    let shortcut_col_w = {
        let mut text_ctx = canvas.text_ctx(1);
        measure_shortcut_column_width(
            desc.items
                .iter()
                .filter(|item| !item.separator)
                .filter_map(|item| item.effective_shortcut_spec()),
            dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            Some(&mut text_ctx),
        )
    };
    let aligned_col_w = (shortcut_col_w > 0.0).then_some(shortcut_col_w);
    let mut shaped_labels: Vec<Vec<unbound_text::GlyphQuad>> = Vec::with_capacity(desc.items.len());
    let mut row_hints: Vec<Option<ShortcutHintDesc>> = Vec::with_capacity(desc.items.len());
    let mut phases: Vec<unbound_widgets::PointerPhase> = Vec::with_capacity(desc.items.len());
    for (index, item) in desc.items.iter().enumerate() {
        let row = desc.item_rect(index);
        if item.separator {
            shaped_labels.push(Vec::new());
            row_hints.push(None);
            phases.push(unbound_widgets::PointerPhase::Idle);
            continue;
        }
        let content_left = row.origin.x + MENU_PANEL_PADDING + 10.0;
        let content_right = (row.max().x - MENU_PANEL_PADDING - 10.0).max(content_left);
        let full_label_w = canvas.labels.metrics(&item.label, 11.5).width;
        let spec = item.effective_shortcut_spec();
        let arb = {
            let mut text_ctx = canvas.text_ctx(1);
            arbitrate_row_shortcut_aligned(
                content_left,
                content_right,
                row.origin.y,
                row.size.y,
                full_label_w,
                spec.as_ref(),
                dialect,
                KbdSize::Xs,
                KbdVariant::Plain,
                row_z,
                aligned_col_w,
                Some(&mut text_ctx),
            )
        };
        let fitted_label =
            ellipsize_menu_label(canvas.labels, &item.label, 12.0, arb.label_max_width);
        let (label_quads, _) = if fitted_label.is_empty() {
            (Vec::new(), Rect::ZERO)
        } else {
            canvas.layout_text(
                &fitted_label,
                Rect::new(content_left, row.origin.y, arb.label_max_width, row.size.y),
                12.0,
                AlignX::Start,
                AlignY::Center,
            )
        };
        let phase = u8::try_from(index)
            .ok()
            .map(|idx| {
                canvas
                    .control_state(
                        target::id(Target::EditorMenuItem(idx)),
                        item.disabled,
                        false,
                    )
                    .phase
            })
            .unwrap_or(unbound_widgets::PointerPhase::Idle);
        shaped_labels.push(label_quads);
        row_hints.push(arb.shortcut_hint);
        phases.push(phase);
    }

    let render_rows: Vec<MenuItemRenderRow<'_>> = (0..desc.items.len())
        .map(|idx| MenuItemRenderRow {
            label_glyphs: shaped_labels[idx].as_slice(),
            shortcut_glyphs: &[],
            phase: phases[idx],
        })
        .collect();
    let menu_state = MenuState {
        highlighted,
        ..MenuState::default()
    };

    let (mut output, _) = emit_menu_with_rows(
        EDITOR_MENU_NODE,
        0,
        desc,
        &menu_state,
        ControlState::default(),
        &render_rows,
    );
    for (index, hint_opt) in row_hints.into_iter().enumerate() {
        let Some(hint_desc) = hint_opt else {
            continue;
        };
        let item_disabled = desc.items[index].disabled;
        let hint_out = emit_shortcut_hint_with_shaper(
            menu_item_node(EDITOR_MENU_NODE, index),
            &hint_desc,
            ControlState {
                disabled: item_disabled,
                ..ControlState::default()
            },
            |text, origin, size| canvas.labels.layout(text, origin, size),
        );
        output.append_child_primitives(hint_out);
    }
    if let Some(footer) = desc.footer.as_ref().filter(|f| f.is_active()) {
        if let Some(divider_rect) = desc.footer_divider_rect() {
            output.primitives.push(unbound_widgets::primitive::surface(
                divider_rect,
                0.0,
                Token::DIVIDER,
                row_z,
            ));
        }
        if let Some(kb_rect) = desc.footer_keyboard_rect() {
            let viewport = desc.viewport.unwrap_or(desc.rect);
            let popover_desc = footer.to_shortcut_popover_desc(kb_rect, viewport);
            let trigger_key = unbound_widgets::menu_footer_keyboard_node(EDITOR_MENU_NODE);
            let popover_key = unbound_widgets::menu_footer_shortcut_popover_key(EDITOR_MENU_NODE);
            let mut text_ctx = canvas.text_ctx(1);
            unbound_widgets::emit_shortcut_hint_popover_into_output_with_text_ctx(
                trigger_key,
                popover_key,
                &popover_desc,
                footer_popover,
                unbound_input::HitLayer::TransientPopup,
                row_z,
                &mut output,
                Some(&mut text_ctx),
            );
        } else {
            footer_popover.close();
        }
    } else {
        footer_popover.close();
    }

    let mut key_map: rustc_hash::FxHashMap<u64, (u64, bool)> = rustc_hash::FxHashMap::default();
    for (index, item) in desc.items.iter().enumerate() {
        if item.separator {
            continue;
        }
        if let Ok(idx) = u8::try_from(index) {
            let target_node = target::id(Target::EditorMenuItem(idx));
            let active = highlighted == Some(index) || canvas.hovered(target_node);
            key_map.insert(
                menu_item_node(EDITOR_MENU_NODE, index),
                (target_node, active),
            );
        }
    }
    for hit in &mut output.sub_hits {
        if let Some(&(target_node, _)) = key_map.get(&hit.node) {
            hit.node = target_node;
            hit.layer = unbound_input::HitLayer::TransientPopup;
        }
    }
    for (sub_key, a11y) in &mut output.sub_a11y {
        if let Some(&(target_node, active)) = key_map.get(sub_key) {
            *sub_key = target_node;
            a11y.selected = active;
        }
    }
    for emit in &mut output.focus_emits {
        if let unbound_widgets::FocusEmit::Node(focus_node) = emit {
            if let Some(&(target_node, _)) = key_map.get(&focus_node.id.raw()) {
                focus_node.id = unbound_input::FocusId::new(target_node);
            }
        }
    }
    // 禁用菜单项同样保留被动热区与禁用无障碍节点，使测试与无障碍朗读均可感知其状态。
    for (index, item) in desc.items.iter().enumerate() {
        if item.separator || !item.disabled {
            continue;
        }
        if let Ok(idx) = u8::try_from(index) {
            let target_node = target::id(Target::EditorMenuItem(idx));
            let row = desc.item_rect(index);
            let mut a11y = unbound_a11y::A11yNode::new(Role::MenuItem, item.label.clone(), row);
            a11y.disabled = true;
            output.sub_hits.push(
                unbound_input::HitRegion::new(
                    target_node,
                    unbound_input::HitLayer::TransientPopup,
                    u32::from(desc.z).saturating_add(1),
                    row,
                )
                .with_cursor(CursorKind::Default),
            );
            output.sub_a11y.push((target_node, a11y));
        }
    }
    output.hit = None;
    output.a11y = None;
    canvas.widget_output(WidgetCatalogId::ContextMenu, 0, &output);
}

/// 壳层悬停工具提示的解析结果（支持纯文本与带 `Kbd` 快捷键徽章的富内容气泡）。
struct ShellTooltipTarget {
    anchor: Rect,
    text: String,
    shortcut: &'static [&'static str],
    placement: unbound_widgets::overlay::Placement,
}

/// 解析当前悬停节点对应的壳层 Tooltip 锚点、双语文案、快捷键徽章与放置方向。
#[expect(clippy::too_many_arguments)]
fn tooltip_target_of(
    state: &GalleryState,
    updater: &crate::updater::ShowcaseUpdater,
    layout: &ShellLayout,
    nav_layout: &NavigationViewLayout,
    page_layout: Option<&PageLayout>,
    window_maximized: bool,
    labels: &mut Labels,
    hovered: Option<u64>,
) -> Option<ShellTooltipTarget> {
    use unbound_widgets::overlay::Placement;

    let hovered_node = hovered?;
    let target = target::decode(hovered_node)?;
    let resolved = match target {
        Target::Snap => ShellTooltipTarget {
            anchor: layout.snap,
            text: state
                .t(if state.pixel_snap {
                    "tooltip.pixel_snap.on"
                } else {
                    "tooltip.pixel_snap.off"
                })
                .to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::DevTools => ShellTooltipTarget {
            anchor: layout.devtools,
            text: if state.show_devtools {
                "Close UI DevTools (F12)".to_owned()
            } else {
                "Open UI DevTools (F12)".to_owned()
            },
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::Hud => ShellTooltipTarget {
            anchor: layout.hud,
            text: state
                .t(if state.show_hud {
                    "tooltip.hud.on"
                } else {
                    "tooltip.hud.off"
                })
                .to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::NavToggle => ShellTooltipTarget {
            anchor: layout.nav_toggle,
            text: state
                .t(if state.active_page == PageId::Settings {
                    "tooltip.nav_toggle.back"
                } else {
                    "tooltip.nav_toggle"
                })
                .to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::LangMenu => ShellTooltipTarget {
            anchor: layout.lang,
            text: state.t("tooltip.lang_menu").to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::ZoomMenu => ShellTooltipTarget {
            anchor: layout.zoom,
            text: state.t("tooltip.zoom_menu").to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::Theme(_) => {
            let key = match pages::settings::current_theme_preference(state) {
                ThemePreference::Light => "tooltip.theme.cycle_light",
                ThemePreference::Dark => "tooltip.theme.cycle_dark",
                ThemePreference::System => {
                    if state.system_dark {
                        "tooltip.theme.cycle_system_dark"
                    } else {
                        "tooltip.theme.cycle_system_light"
                    }
                }
                ThemePreference::HighContrast => "tooltip.theme.cycle_high_contrast",
            };
            ShellTooltipTarget {
                anchor: layout.theme,
                text: state.t(key).to_owned(),
                shortcut: &[],
                placement: Placement::Bottom,
            }
        }
        Target::Search if layout.search.size.x > 0.0 => ShellTooltipTarget {
            anchor: layout.search,
            text: state.t("tooltip.search.label").to_owned(),
            shortcut: &["Ctrl", "K"],
            placement: Placement::Bottom,
        },
        Target::WindowMinimize => ShellTooltipTarget {
            anchor: layout.window_minimize,
            text: state.t("tooltip.window.minimize").to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::WindowMaximize => ShellTooltipTarget {
            anchor: layout.window_maximize,
            text: state
                .t(if window_maximized {
                    "tooltip.window.restore"
                } else {
                    "tooltip.window.maximize"
                })
                .to_owned(),
            shortcut: &[],
            placement: Placement::Bottom,
        },
        Target::WindowClose => ShellTooltipTarget {
            anchor: layout.window_close,
            text: state.t("tooltip.window.close").to_owned(),
            shortcut: &["Alt", "F4"],
            placement: Placement::Bottom,
        },
        Target::Footer(idx) => {
            let row = nav_layout
                .rows
                .iter()
                .find(|row| row.item_id() == Some(hovered_node))?;
            let key = if idx == 0 {
                "tooltip.footer.telemetry"
            } else {
                "tooltip.footer.settings"
            };
            ShellTooltipTarget {
                anchor: row.rect,
                text: state.t(key).to_owned(),
                shortcut: &[],
                placement: Placement::Right,
            }
        }
        Target::NavPage(_)
        | Target::NavCategory(_)
        | Target::NavOrigin(_)
        | Target::NavComponent(_)
        | Target::NavRoadmap(_)
        | Target::NavLabGroup(_) => {
            let row = nav_layout
                .rows
                .iter()
                .chain(nav_layout.flyout_rows.iter())
                .chain(nav_layout.overflow_rows.iter())
                .find(|row| row.item_id() == Some(hovered_node))?;
            let NavigationViewRowKind::Item { item, depth, .. } = &row.kind else {
                return None;
            };
            let compact_rail = !nav_layout.is_top
                && nav_layout.overlay_rect.is_none()
                && nav_layout.pane_rect.width() <= NAVIGATION_VIEW_COMPACT_PANE_LENGTH + 4.0;
            let chevron_w = if item.children.is_empty() { 0.0 } else { 20.0 };
            let avail_text_w =
                (row.rect.width() - 44.0 - (*depth as f32) * 24.0 - chevron_w).max(0.0);
            let label_w = labels.measure(&item.content, 12.0).x;
            if !compact_rail && row.rect.width() > 56.0 && label_w <= avail_text_w {
                return None;
            }
            ShellTooltipTarget {
                anchor: row.rect,
                text: item.content.clone(),
                shortcut: &[],
                placement: Placement::Right,
            }
        }
        Target::Code(page_idx, card_idx) => {
            let page = page_layout?;
            if page.page.index() as u8 != page_idx {
                return None;
            }
            let card = page
                .cards
                .iter()
                .find(|card| card.index as u8 == card_idx)?;
            if card.code_bar.max().y <= layout.content.origin.y
                || card.code_bar.origin.y >= layout.content.max().y
            {
                return None;
            }
            let open = state.code_open(page.page, card_idx);
            ShellTooltipTarget {
                anchor: card.code_bar,
                text: state
                    .t(if open {
                        "tooltip.code.collapse"
                    } else {
                        "tooltip.code.expand"
                    })
                    .to_owned(),
                shortcut: &[],
                placement: Placement::Top,
            }
        }
        Target::ShellUpdateBadge => ShellTooltipTarget {
            anchor: shell_update_badge_rect(layout, nav_layout),
            text: shell_update_badge_tooltip_text(updater, state),
            shortcut: &[],
            placement: Placement::Top,
        },
        _ => return None,
    };
    if resolved.anchor.size.x <= 0.0 || resolved.anchor.size.y <= 0.0 {
        return None;
    }
    Some(resolved)
}

/// 壳层全部交互入口的悬停 Tooltip（统一走 Win11 默认纯文本或 `Kbd` 富内容桥接）。
#[expect(clippy::too_many_arguments)]
fn draw_top_bar_tooltip(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    updater: &crate::updater::ShowcaseUpdater,
    layout: &ShellLayout,
    nav_layout: &NavigationViewLayout,
    page_layout: Option<&PageLayout>,
    window_maximized: bool,
    hovered: Option<u64>,
) {
    let Some(hovered_node) = hovered else {
        return;
    };
    let Some(target) = tooltip_target_of(
        state,
        updater,
        layout,
        nav_layout,
        page_layout,
        window_maximized,
        canvas.labels,
        hovered,
    ) else {
        return;
    };

    if target.shortcut.is_empty() {
        canvas.emit_tooltip_plain(
            TOP_BAR_TOOLTIP_NODE,
            hovered_node,
            target.anchor,
            layout.viewport,
            &target.text,
            target.placement,
        );
    } else {
        canvas.emit_tooltip_with_shortcut(
            TOP_BAR_TOOLTIP_NODE,
            hovered_node,
            target.anchor,
            layout.viewport,
            &target.text,
            target.shortcut,
            target.placement,
        );
    }
}

/// 构造与顶栏对齐的独立窗口控制按钮组描述符（ADR-0029）。
fn window_caption_buttons_desc(top_bar: Rect, window_maximized: bool) -> WindowCaptionButtons {
    WindowCaptionButtons::new()
        .height(top_bar.size.y)
        .button_width(46.0)
        .maximized(window_maximized)
        .focused(true)
        .minimize_id(target::id(Target::WindowMinimize))
        .maximize_id(target::id(Target::WindowMaximize))
        .close_id(target::id(Target::WindowClose))
}

fn draw_window_controls(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    layout: &ShellLayout,
    window_maximized: bool,
    atlas_clock: u64,
) {
    let desc = window_caption_buttons_desc(layout.top_bar, window_maximized);
    let states = WindowCaptionButtonControlStates {
        minimize: canvas.control_state(desc.minimize_id, false, false),
        maximize: canvas.control_state(desc.maximize_id, false, false),
        close: canvas.control_state(desc.close_id, false, false),
    };
    let caption_out = {
        let mut text_ctx = canvas.text_ctx(atlas_clock);
        emit_window_caption_buttons(
            &desc,
            layout.top_bar,
            window_maximized,
            states,
            &mut text_ctx,
        )
    };
    for mut entry in caption_out.entries {
        if let Some(a11y) = entry.output.a11y.as_mut() {
            a11y.label = match entry.kind {
                unbound_widgets::WindowCaptionKind::Minimize => {
                    state.t("window.minimize").to_owned()
                }
                unbound_widgets::WindowCaptionKind::Maximize { maximized } => state
                    .t(if maximized {
                        "tooltip.window.restore"
                    } else {
                        "window.maximize"
                    })
                    .to_owned(),
                unbound_widgets::WindowCaptionKind::Close => state.t("window.close").to_owned(),
            };
        }
        canvas.control_output(entry.node, &entry.output);
    }
}

/// 判断节点 ID 是否属于 Showcase 导航项（页面、目录组件或页脚快捷入口）。
const fn is_nav_item_node(node: u64) -> bool {
    matches!(
        target::decode(node),
        Some(
            Target::NavPage(_)
                | Target::NavCategory(_)
                | Target::NavOrigin(_)
                | Target::NavComponent(_)
                | Target::NavRoadmap(_)
                | Target::NavLabGroup(_)
                | Target::Footer(_)
        )
    )
}

/// 为每个页面分配稳定的 `FluentIcon`，用于 `Auto` 紧凑图标栏与展开导航树。
const fn nav_page_icon(page: PageId) -> FluentIcon {
    match page {
        PageId::Home => FluentIcon::Grid,
        PageId::Components => FluentIcon::ChevronDown,
        PageId::Telemetry => FluentIcon::Chart,
        PageId::Settings => FluentIcon::Settings,
        PageId::PathPicker => FluentIcon::Folder,
        PageId::DagTable => FluentIcon::GitBranch,
        _ => match page.category() {
            CategoryId::Design => FluentIcon::Layers,
            CategoryId::Components => FluentIcon::Grid,
            CategoryId::Layout => FluentIcon::Grid,
            CategoryId::Collections => FluentIcon::Chart,
            CategoryId::Motion => FluentIcon::Layers,
            CategoryId::System => FluentIcon::Chart,
            _ => FluentIcon::Snap,
        },
    }
}

/// 计算 `NavigationView` 主体矩形：侧边栏展开时在顶部为独立视图切换器预留固定槽位高度。
fn nav_body_rect(viewport: Rect, pane_open: bool) -> Rect {
    let top_inset = if pane_open {
        NAV_SWITCHER_SLOT_HEIGHT
    } else {
        0.0
    };
    let top = viewport.origin.y + crate::layout_tree::TOP_BAR_HEIGHT + top_inset;
    Rect::new(
        viewport.origin.x,
        top,
        viewport.size.x,
        (viewport.origin.y + viewport.size.y - top).max(0.0),
    )
}

/// 计算侧边栏顶部独立视图切换器的外框矩形；设置页、侧边栏收起或宽度不足时返回 `None` 自动隐藏。
fn sidebar_switcher_bar_rect(
    top_bar: Rect,
    nav_layout: &NavigationViewLayout,
    is_pane_open: bool,
    active_page: PageId,
) -> Option<Rect> {
    if active_page == PageId::Settings || !is_pane_open || nav_layout.is_top {
        return None;
    }
    let active_pane = nav_layout.overlay_rect.unwrap_or(nav_layout.pane_rect);
    if active_pane.width() < NAV_SWITCHER_MIN_PANE_WIDTH {
        return None;
    }
    Some(Rect::new(
        active_pane.origin.x,
        top_bar.max().y,
        active_pane.width(),
        NAV_SWITCHER_SLOT_HEIGHT,
    ))
}

/// 侧边栏分类分组的紧凑中英文标题（搭配尾部计数时在 248px 窗格内不溢出截断）。
const fn category_sidebar_label(cat: ControlCategory, locale: unbound_app::Locale) -> &'static str {
    if locale.is_zh() {
        match cat {
            ControlCategory::BasicInput => "基础输入", // lang-ok: zh-CN localized sidebar category
            ControlCategory::TextAndForm => "文本与表单", // lang-ok: zh-CN localized sidebar category
            ControlCategory::DateAndTime => "日期与时间", // lang-ok: zh-CN localized sidebar category
            ControlCategory::CollectionsAndData => "集合与数据", // lang-ok: zh-CN localized sidebar category
            ControlCategory::LayoutAndContainers => "布局与容器", // lang-ok: zh-CN localized sidebar category
            ControlCategory::Navigation => "导航与路径", // lang-ok: zh-CN localized sidebar category
            ControlCategory::MenusAndToolbars => "菜单与工具栏", // lang-ok: zh-CN localized sidebar category
            ControlCategory::DialogsAndOverlays => "对话框与浮层", // lang-ok: zh-CN localized sidebar category
            ControlCategory::StatusMediaAndScrolling => "状态与媒体", // lang-ok: zh-CN localized sidebar category
            ControlCategory::CanvasGraphAndDevTools => "画布与工作台", // lang-ok: zh-CN localized sidebar category
        }
    } else {
        match cat {
            ControlCategory::BasicInput => "Basic Input",
            ControlCategory::TextAndForm => "Text & Form",
            ControlCategory::DateAndTime => "Date & Time",
            ControlCategory::CollectionsAndData => "Collections",
            ControlCategory::LayoutAndContainers => "Layout",
            ControlCategory::Navigation => "Navigation",
            ControlCategory::MenusAndToolbars => "Menus & Bars",
            ControlCategory::DialogsAndOverlays => "Dialogs",
            ControlCategory::StatusMediaAndScrolling => "Status & Media",
            ControlCategory::CanvasGraphAndDevTools => "Canvas & Dev",
        }
    }
}

/// 构造当前展厅状态对应的规范 [`NavigationViewDesc`]（ADR-0026、ADR-0053）。
fn build_navigation_view_desc(
    state: &GalleryState,
    viewport: Rect,
    hovered_item: Option<u64>,
    pane_open: bool,
) -> NavigationViewDesc {
    let body_rect = nav_body_rect(viewport, pane_open);

    let mut menu_items = Vec::with_capacity(64);
    menu_items.push(NavigationViewMenuItem::item(
        NavigationViewItem::new(
            target::id(Target::NavPage(PageId::Home.index() as u8)),
            state.t("nav.home"),
        )
        .with_icon(FluentIcon::Grid),
    ));
    menu_items.push(NavigationViewMenuItem::separator());

    // 域一：组件目录（分组模式切换由壳层顶部独立切换器承载，导航树保持纯洁）
    menu_items.push(NavigationViewMenuItem::header(
        CategoryId::Components.localized_label(state.locale),
    ));
    menu_items.push(NavigationViewMenuItem::item(
        NavigationViewItem::new(
            target::id(Target::NavPage(PageId::Components.index() as u8)),
            PageId::Components.localized_info(state.locale).short,
        )
        .with_icon(FluentIcon::Grid),
    ));
    match state.nav_tree_mode {
        crate::state::NavTreeMode::ByCategory => {
            for cat in ControlCategory::ALL {
                let mut children: Vec<NavigationViewMenuItem> = cat
                    .controls()
                    .map(|comp_id| {
                        NavigationViewMenuItem::item(
                            NavigationViewItem::new(
                                target::id(Target::NavComponent(comp_id as u8)),
                                pages::component_nav_label_localized(comp_id, state.locale),
                            )
                            .with_icon(FluentIcon::Dot),
                        )
                    })
                    .collect();
                let impl_count = children.len();
                let mut planned_count = 0usize;
                for (r_idx, entry) in ControlRoadmap::ALL.iter().enumerate() {
                    if entry.category == cat {
                        planned_count += 1;
                        if state.include_planned_controls {
                            children.push(NavigationViewMenuItem::item(
                                NavigationViewItem::new(
                                    target::id(Target::NavRoadmap(r_idx as u8)),
                                    format!("{} [Planned]", entry.canonical_name),
                                )
                                .with_icon(FluentIcon::Dot),
                            ));
                        }
                    }
                }
                let total_count = impl_count + planned_count;
                let short_label = category_sidebar_label(cat, state.locale);
                let group_label = if state.include_planned_controls && planned_count > 0 {
                    format!("{short_label} ({impl_count}/{total_count})")
                } else {
                    format!("{short_label} ({impl_count})")
                };
                menu_items.push(NavigationViewMenuItem::item(
                    NavigationViewItem::new(
                        target::id(Target::NavCategory(cat.index() as u8)),
                        group_label,
                    )
                    .with_icon(pages::category_shell_icon(cat))
                    .with_children(children),
                ));
            }
        }
        crate::state::NavTreeMode::ByOrigin => {
            for (o_idx, origin) in ControlOrigin::ALL.iter().copied().enumerate() {
                let mut children: Vec<NavigationViewMenuItem> =
                    WidgetCatalogId::ids_in_origin(origin)
                        .map(|comp_id| {
                            NavigationViewMenuItem::item(
                                NavigationViewItem::new(
                                    target::id(Target::NavComponent(comp_id as u8)),
                                    pages::component_nav_label_localized(comp_id, state.locale),
                                )
                                .with_icon(FluentIcon::Dot),
                            )
                        })
                        .collect();
                let impl_count = children.len();
                let mut planned_count = 0usize;
                for (r_idx, entry) in ControlRoadmap::ALL.iter().enumerate() {
                    if entry.origin == origin {
                        planned_count += 1;
                        if state.include_planned_controls {
                            children.push(NavigationViewMenuItem::item(
                                NavigationViewItem::new(
                                    target::id(Target::NavRoadmap(r_idx as u8)),
                                    format!("{} [Planned]", entry.canonical_name),
                                )
                                .with_icon(FluentIcon::Dot),
                            ));
                        }
                    }
                }
                let total_count = impl_count + planned_count;
                let group_label = if state.include_planned_controls {
                    // 含规划组件模式下保留零实现社区来历分组，统一展示 `已实现/总计`（ADR-0053）。
                    if total_count == 0 {
                        continue;
                    }
                    format!("{} ({impl_count}/{total_count})", origin.badge_label())
                } else {
                    // 仅看已实现模式下隐藏零实现社区来历分组，仅展示已实现数量。
                    if impl_count == 0 {
                        continue;
                    }
                    format!("{} ({impl_count})", origin.badge_label())
                };
                menu_items.push(NavigationViewMenuItem::item(
                    NavigationViewItem::new(
                        target::id(Target::NavOrigin(o_idx as u8)),
                        group_label,
                    )
                    .with_icon(FluentIcon::Layers)
                    .with_children(children),
                ));
            }
        }
    }

    // 域二：收敛为两个默认折叠的顶层分组（设计指南 & 专题实验室），彻底消除重名与平铺噪音；
    // Settings 与 Telemetry 已移出主分类树，唯一归属下方固定页脚。
    menu_items.push(NavigationViewMenuItem::separator());
    let design_children: Vec<NavigationViewMenuItem> = CategoryId::Design
        .pages()
        .iter()
        .map(|page| {
            NavigationViewMenuItem::item(
                NavigationViewItem::new(
                    target::id(Target::NavPage(page.index() as u8)),
                    page.localized_info(state.locale).short,
                )
                .with_icon(nav_page_icon(*page)),
            )
        })
        .collect();
    menu_items.push(NavigationViewMenuItem::item(
        NavigationViewItem::new(
            target::id(Target::NavLabGroup(0)),
            state.t("nav.group.design_guidance"),
        )
        .with_icon(FluentIcon::Layers)
        .with_children(design_children),
    ));

    let mut lab_children: Vec<NavigationViewMenuItem> = Vec::new();
    for category in CategoryId::ALL {
        if matches!(category, CategoryId::Components | CategoryId::Design) {
            continue;
        }
        for page in category.pages() {
            lab_children.push(NavigationViewMenuItem::item(
                NavigationViewItem::new(
                    target::id(Target::NavPage(page.index() as u8)),
                    page.localized_info(state.locale).short,
                )
                .with_icon(nav_page_icon(*page)),
            ));
        }
    }
    menu_items.push(NavigationViewMenuItem::item(
        NavigationViewItem::new(
            target::id(Target::NavLabGroup(1)),
            state.t("nav.group.feature_labs"),
        )
        .with_icon(FluentIcon::Chart)
        .with_children(lab_children),
    ));

    let footer_menu_items = vec![
        NavigationViewMenuItem::item(
            NavigationViewItem::new(
                target::id(Target::Footer(0)),
                state.t("nav.footer.telemetry"),
            )
            .with_icon(FluentIcon::Chart),
        ),
        NavigationViewMenuItem::item(
            NavigationViewItem::new(
                target::id(Target::Footer(1)),
                state.t("nav.footer.settings"),
            )
            .with_icon(FluentIcon::Settings),
        ),
    ];

    let selected = if state.active_page == PageId::Components {
        if let Some(r_idx) = state.active_roadmap {
            Some(target::id(Target::NavRoadmap(r_idx as u8)))
        } else if let Some(comp_id) = state.active_component {
            Some(target::id(Target::NavComponent(comp_id as u8)))
        } else if let Some(origin) = state.active_origin {
            Some(target::id(Target::NavOrigin(origin as u8)))
        } else if let Some(cat) = state.active_category {
            Some(target::id(Target::NavCategory(cat.index() as u8)))
        } else {
            Some(target::id(
                Target::NavPage(PageId::Components.index() as u8),
            ))
        }
    } else if state.active_page == PageId::Telemetry {
        Some(target::id(Target::Footer(0)))
    } else if state.active_page == PageId::Settings {
        Some(target::id(Target::Footer(1)))
    } else {
        Some(target::id(Target::NavPage(state.active_page.index() as u8)))
    };

    let pane_display_mode = if state.active_page == PageId::Settings {
        NavigationViewPaneDisplayMode::LeftCompact
    } else {
        NavigationViewPaneDisplayMode::Auto
    };
    let mut desc = NavigationViewDesc::new(body_rect, menu_items)
        .pane_display_mode(pane_display_mode)
        .open_pane_length(NAV_OPEN_PANE_LENGTH)
        .compact_pane_length(NAVIGATION_VIEW_COMPACT_PANE_LENGTH)
        .is_pane_toggle_button_visible(false)
        .is_back_button_visible(NavigationViewBackButtonVisible::Collapsed)
        .is_settings_visible(false)
        .footer_menu_items(footer_menu_items)
        .selected_item(selected)
        .hovered_item(hovered_item)
        .label("NavigationView");
    desc.always_show_header = false;
    desc
}

/// 发射 `NavigationView` 底层背景（窗格透明底与内容区圆角卡片），需置于页面内容之前。
fn draw_navigation_view_shell_backdrop(
    canvas: &mut Canvas<'_>,
    nav_output: &WidgetOutput,
    layout: &ShellLayout,
    page_transparent: bool,
) {
    let backdrop_count = nav_output.primitives.len().min(2);
    if backdrop_count == 0 {
        return;
    }
    let palette = *canvas.palette;
    let mut primitives = nav_output.primitives[..backdrop_count].to_vec();
    // 侧边栏顶部为独立视图切换器预留槽位时，右侧内容区圆角卡片仍须贴齐标题栏下沿；
    // 页面背景模式为 Solid 或高对比度时将内容区底板切换为实底 Token::SURFACE。
    if let Some(content_card) = primitives.get_mut(1) {
        content_card.local_pos[1] = layout.content.origin.y;
        content_card.size[1] = layout.content.size.y;
        if !page_transparent {
            content_card.fill_token_or_uv = u32::from(palette.surface);
        }
    }
    let slice = WidgetOutput {
        primitives,
        ..Default::default()
    };
    canvas.control_output(0, &slice);
}

/// 在侧边栏顶部独立槽位绘制紧凑的视图切换器（`Category | Origin` 分段切换条 + 轻量 `Planned` 显隐开关，ADR-0053）。
fn draw_sidebar_grouping_switcher(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    layout: &ShellLayout,
    nav_layout: &NavigationViewLayout,
    nav_view: &NavigationViewState,
) {
    let Some(bar_rect) = sidebar_switcher_bar_rect(
        layout.top_bar,
        nav_layout,
        nav_view.is_pane_open,
        state.active_page,
    ) else {
        return;
    };
    let palette = *canvas.palette;
    let zh = state.locale.is_zh();

    // Compact/Minimal 浮层展开态下统一经声明式 `SurfaceChrome::overlay` 绘制底板（ADR-0085）。
    if nav_layout.overlay_rect.is_some() {
        let chrome = unbound_widgets::SurfaceChrome::overlay(bar_rect, canvas.z())
            .with_radius(0.0)
            .with_border_width(0.0);
        canvas.surface_chrome(chrome);
    }
    canvas.divider(
        bar_rect.origin.x + 8.0,
        bar_rect.max().y - 1.0,
        (bar_rect.width() - 16.0).max(0.0),
    );

    let pad_x = 8.0_f32;
    let gap = 6.0_f32;
    let ctrl_h = 26.0_f32;
    let inner_x = bar_rect.origin.x + pad_x;
    let inner_w = (bar_rect.width() - pad_x * 2.0).max(120.0);
    let ctrl_y = bar_rect.origin.y + (bar_rect.height() - ctrl_h) * 0.5;

    let planned_label = if zh {
        "规划" // lang-ok: zh-CN localized sidebar toggle
    } else {
        "Planned"
    };
    let planned_w = (canvas.labels.measure(planned_label, 12.0).x + 18.0).clamp(56.0, 78.0);
    let seg_w = (inner_w - planned_w - gap).max(96.0);
    let seg_rect = Rect::new(inner_x, ctrl_y, seg_w, ctrl_h);
    let planned_x = seg_rect.max().x + gap;
    let planned_rect = Rect::new(
        planned_x,
        ctrl_y,
        (bar_rect.max().x - pad_x - planned_x).max(44.0),
        ctrl_h,
    );

    // 左侧分段切换条外轨：与导航项行样式清晰区隔，仅切换分组模式不改变当前页面高亮。
    canvas.rect(
        seg_rect,
        4.0,
        palette.surface,
        palette.card_border,
        1.0,
        0.0,
    );

    let inset = 2.0_f32;
    let seg_inner_h = (ctrl_h - inset * 2.0).max(16.0);
    let half_w = ((seg_rect.width() - inset * 2.0) * 0.5).max(40.0);
    let cat_rect = Rect::new(
        seg_rect.origin.x + inset,
        seg_rect.origin.y + inset,
        half_w,
        seg_inner_h,
    );
    let origin_rect = Rect::new(
        cat_rect.max().x,
        seg_rect.origin.y + inset,
        (seg_rect.max().x - inset - cat_rect.max().x).max(40.0),
        seg_inner_h,
    );

    let cat_label = if zh {
        "按分类" // lang-ok: zh-CN localized sidebar switcher
    } else {
        "Category"
    };
    let origin_label = if zh {
        "按来历" // lang-ok: zh-CN localized sidebar switcher
    } else {
        "Origin"
    };
    let is_cat = state.nav_tree_mode == crate::state::NavTreeMode::ByCategory;
    let is_origin = state.nav_tree_mode == crate::state::NavTreeMode::ByOrigin;

    for (mode, rect, label, active) in [
        (0u8, cat_rect, cat_label, is_cat),
        (1u8, origin_rect, origin_label, is_origin),
    ] {
        let node = target::id(Target::NavTreeModeToggle(mode));
        let start = canvas.span_start();
        let visual = canvas.visual(node, false);
        let fill = if active {
            palette.primary_soft
        } else if visual.is_hovered() {
            palette.control_hover
        } else {
            0
        };
        let border = if active { palette.primary } else { 0 };
        let border_w = if active { 1.0 } else { 0.0 };
        let fg = if active {
            palette.primary
        } else if visual.is_hovered() {
            palette.text
        } else {
            palette.text_muted
        };
        canvas.rect(rect, 4.0, fill, border, border_w, 0.0);
        canvas.text(label, rect, 12.0, fg, AlignX::Center, AlignY::Center);
        canvas.record_span(node, start);
        canvas.control(
            node,
            rect,
            Role::Button,
            label,
            CursorKind::Pointer,
            false,
            active,
        );
    }

    // 右侧轻量 Planned 中性柔底切换开关：与内容页 `include_planned_controls` 双向同步。
    let planned_active = state.include_planned_controls;
    let planned_node = target::id(Target::ControlPlannedToggle(u8::from(!planned_active)));
    let start = canvas.span_start();
    let visual = canvas.visual(planned_node, false);
    let fill = if planned_active {
        palette.primary_soft
    } else if visual.is_hovered() {
        palette.control_hover
    } else {
        palette.card_bg
    };
    let border = palette.card_border;
    let fg = if planned_active || visual.is_hovered() {
        palette.text
    } else {
        palette.text_muted
    };
    canvas.rect(planned_rect, 4.0, fill, border, 1.0, 0.0);
    if planned_active {
        let bar_w = (planned_rect.size.x - 12.0).max(12.0);
        canvas.rect(
            Rect::new(
                planned_rect.origin.x + (planned_rect.size.x - bar_w) * 0.5,
                planned_rect.max().y - 2.0,
                bar_w,
                2.0,
            ),
            0.0,
            palette.primary,
            0,
            0.0,
            0.0,
        );
    }
    canvas.text(
        planned_label,
        planned_rect,
        12.0,
        fg,
        AlignX::Center,
        AlignY::Center,
    );
    canvas.record_span(planned_node, start);
    canvas.control(
        planned_node,
        planned_rect,
        Role::Button,
        planned_label,
        CursorKind::Pointer,
        false,
        planned_active,
    );
}

/// 发射 `NavigationView` 窗格条目、Overlay 浮层与子菜单 Flyout，并将子热区标识还原为规范 `target::id`。
fn draw_navigation_view_pane(
    canvas: &mut Canvas<'_>,
    nav_output: &WidgetOutput,
    nav_layout: &NavigationViewLayout,
) {
    let backdrop_count = nav_output.primitives.len().min(2);
    // 建立 `navigation_view_row_node(NAV_VIEW_NODE, item_id) -> (item_id, is_main_menu_row)` 映射表。
    let mut row_map: rustc_hash::FxHashMap<u64, (u64, bool)> = rustc_hash::FxHashMap::default();
    for row in &nav_layout.rows {
        if let Some(item_id) = row.item_id() {
            let is_main = matches!(row.kind, NavigationViewRowKind::Item { .. });
            row_map.insert(
                navigation_view_row_node(NAV_VIEW_NODE, item_id),
                (item_id, is_main),
            );
        }
    }
    for row in &nav_layout.flyout_rows {
        if let Some(item_id) = row.item_id() {
            row_map.insert(
                navigation_view_row_node(NAV_VIEW_NODE, item_id),
                (item_id, false),
            );
        }
    }

    let menu_clip = unbound_input::ClipRect::new(nav_layout.menu_viewport_rect);
    let mut remapped_hits = Vec::with_capacity(nav_output.sub_hits.len());
    for mut hit in nav_output.sub_hits.iter().cloned() {
        if hit.node == NAV_SCROLLBAR_THUMB_NODE || hit.node == NAV_SCROLLBAR_TRACK_NODE {
            remapped_hits.push(hit);
        } else if let Some(&(item_id, is_main)) = row_map.get(&hit.node) {
            hit.node = item_id;
            if is_main && nav_layout.menu_viewport_rect.height() > 0.0 {
                hit = hit.with_clip(menu_clip);
            }
            remapped_hits.push(hit);
        }
    }

    let mut remapped_a11y = Vec::with_capacity(nav_output.sub_a11y.len());
    for (sub_key, a11y) in &nav_output.sub_a11y {
        if let Some(&(item_id, _)) = row_map.get(sub_key) {
            remapped_a11y.push((item_id, a11y.clone()));
        }
    }

    let mut remapped_focus = Vec::with_capacity(nav_output.focus_emits.len());
    for emit in &nav_output.focus_emits {
        match emit {
            unbound_widgets::FocusEmit::BeginScope(scope) => {
                remapped_focus.push(unbound_widgets::FocusEmit::BeginScope(*scope));
            }
            unbound_widgets::FocusEmit::EndScope => {
                remapped_focus.push(unbound_widgets::FocusEmit::EndScope);
            }
            unbound_widgets::FocusEmit::Node(focus_node) => {
                if let Some(&(item_id, _)) = row_map.get(&focus_node.id.raw()) {
                    let mut cloned = *focus_node;
                    cloned.id = unbound_input::FocusId::new(item_id);
                    remapped_focus.push(unbound_widgets::FocusEmit::Node(cloned));
                }
            }
        }
    }

    let pane_out = WidgetOutput {
        primitives: nav_output.primitives[backdrop_count..].to_vec(),
        payloads: nav_output.payloads.clone(),
        clips: nav_output.clips.clone(),
        hit: None,
        a11y: None,
        focusable: false,
        sub_hits: remapped_hits.into(),
        sub_a11y: remapped_a11y.into(),
        focus_emits: remapped_focus.into(),
        scroll_areas: Default::default(),
        overlays: nav_output.overlays.clone(),
        surfaces: nav_output.surfaces.clone(),
        icons: nav_output.icons.clone(),
        focus_visual: nav_output.focus_visual,
        ..Default::default()
    };

    // Overlay 浮层态（`overlay_rect.is_some()`）不施加外框裁剪，以免切掉 `SurfaceChrome::panel` 的外扩阴影。
    let clip_rect = nav_layout.pane_rect;
    let has_flyout = nav_layout.flyout_rect.is_some();
    let is_overlay = nav_layout.overlay_rect.is_some();
    let prim_base =
        if !has_flyout && !is_overlay && clip_rect.width() > 0.0 && clip_rect.height() > 0.0 {
            canvas.begin_clip(clip_rect);
            let base =
                canvas.widget_output_with_prim_start(WidgetCatalogId::NavigationView, 0, &pane_out);
            canvas.end_clip();
            base
        } else {
            canvas.widget_output_with_prim_start(WidgetCatalogId::NavigationView, 0, &pane_out)
        };
    // 按行记录精确的图元跨度 `[start, end)`，确保悬停单行导航项时的脏切片归因于该行自身。
    // 焦点环已迁移至声明式 Focus Adorner，各行跨度由相邻导航行起始图元界定。
    let mut cursor = 0usize;
    let prims = &pane_out.primitives;
    let approx = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() < 0.1;
    let mut row_starts: Vec<(u64, usize)> = Vec::new();
    for row in &nav_layout.rows {
        let Some(item_id) = row.item_id() else {
            continue;
        };
        let row_pos = [row.rect.origin.x, row.rect.origin.y];
        let row_size = [row.rect.size.x, row.rect.size.y];
        if let Some(rel_start) = prims[cursor..]
            .iter()
            .position(|p| approx(p.local_pos, row_pos) && approx(p.size, row_size))
        {
            let start_idx = cursor + rel_start;
            row_starts.push((item_id, start_idx));
            cursor = start_idx + 1;
        }
    }
    for (idx, &(item_id, start_idx)) in row_starts.iter().enumerate() {
        let end_idx = row_starts
            .get(idx + 1)
            .map_or(prims.len(), |&(_, next_start)| next_start);
        canvas.record_exact_span(item_id, prim_base + start_idx, prim_base + end_idx);
    }
}

/// 绘制主壳层顶部全局真实自更新横幅（数据源为 `GalleryApp::updater`，与组件沙箱完全隔离）。
fn draw_shell_update_banner(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    layout: &ShellLayout,
    updater: &crate::updater::ShowcaseUpdater,
) {
    let Some(banner_state) = updater.active_banner_state() else {
        return;
    };
    let width = (layout.content.size.x - 32.0).max(260.0);
    if width <= 0.0 || layout.content.size.y < unbound_widgets::UPDATE_BANNER_DEFAULT_HEIGHT + 16.0
    {
        return;
    }
    let rect = Rect::new(
        layout.content.origin.x + 16.0,
        layout.content.origin.y + 10.0,
        width,
        unbound_widgets::UPDATE_BANNER_DEFAULT_HEIGHT,
    );
    let managed_readonly = matches!(
        updater.bridge().banner_snapshot(),
        unbound_updater_ui::UpdateBannerSnapshot::Available {
            managed_readonly: true,
            ..
        }
    );
    let node = target::id(Target::ShellUpdateBanner);
    let desc = unbound_widgets::UpdateBannerDesc::new(rect, banner_state)
        .with_labels(crate::updater::localized_banner_labels(
            state.locale,
            managed_readonly,
        ))
        .with_z(620);
    let parts = unbound_widgets::UpdateBannerPartStates {
        container: canvas.control_state(node, false, false),
        primary: canvas.control_state(
            unbound_widgets::update_banner_primary_node(node),
            false,
            false,
        ),
        secondary: canvas.control_state(
            unbound_widgets::update_banner_secondary_node(node),
            false,
            false,
        ),
        dismiss: canvas.control_state(
            unbound_widgets::update_banner_dismiss_node(node),
            false,
            false,
        ),
    };
    let banner_layout = desc.layout();
    let out =
        unbound_widgets::emit_update_banner_with_shaper(node, &desc, parts, |text, r, size| {
            let align = if r == banner_layout.text_rect {
                AlignX::Start
            } else {
                AlignX::Center
            };
            canvas.layout_text(text, r, size, align, AlignY::Center).0
        });
    canvas.control_output(node, &out);
}

/// 更新提示徽标的命中槽位尺寸（逻辑像素）。
///
/// 槽位放大到 20dp 既给悬停光环留出每侧 3dp 的外扩空间，也把纯视图命中区从
/// 14dp 抬到更易命中的尺寸（ADR-0121）。
const SHELL_UPDATE_BADGE_SIZE: f32 = 20.0;

/// 计算主壳层全局更新提示徽标的绘制矩形：优先贴在侧边栏 Settings 页脚右内侧，
/// 页脚在当前导航布局中不可见（折叠 / 极窄）时回退到顶栏品牌徽标右侧。
fn shell_update_badge_rect(layout: &ShellLayout, nav_layout: &NavigationViewLayout) -> Rect {
    let settings_footer_id = target::id(Target::Footer(1));
    nav_layout
        .rows
        .iter()
        .find(|row| row.item_id() == Some(settings_footer_id))
        .map(|row| {
            Rect::new(
                (row.rect.max().x - SHELL_UPDATE_BADGE_SIZE - 10.0).max(row.rect.origin.x + 4.0),
                row.rect.center().y - SHELL_UPDATE_BADGE_SIZE * 0.5,
                SHELL_UPDATE_BADGE_SIZE,
                SHELL_UPDATE_BADGE_SIZE,
            )
        })
        .unwrap_or_else(|| {
            Rect::new(
                layout.top_bar.origin.x + 72.0,
                layout.top_bar.origin.y + (layout.top_bar.size.y - SHELL_UPDATE_BADGE_SIZE) * 0.5,
                SHELL_UPDATE_BADGE_SIZE,
                SHELL_UPDATE_BADGE_SIZE,
            )
        })
}

/// 构造更新提示徽标的悬停 Tooltip 文案：版本标签、后台下载进度与徽标状态同源头
/// （更新运行时快照），覆盖可用更新、后台自动下载百分比、静默失败降级与就绪态（ADR-0121）。
fn shell_update_badge_tooltip_text(
    updater: &crate::updater::ShowcaseUpdater,
    state: &GalleryState,
) -> String {
    updater.badge_tooltip_text(
        &state.settings_controller.view_state().updates_runtime.phase,
        crate::updater::UpdateBadgeTooltipLabels {
            available: state.t("tooltip.update_available"),
            downloading_background: state.t("tooltip.update_downloading_bg"),
            downloading_manual: state.t("tooltip.update_downloading"),
            ready_to_restart: state.t("tooltip.update_ready"),
            generic: state.t("tooltip.update_badge"),
        },
    )
}

/// 在侧边栏 Settings 页脚（或折叠态顶栏品牌徽标旁）绘制主壳层全局真实更新状态徽标。
fn draw_shell_update_badge(
    canvas: &mut Canvas<'_>,
    layout: &ShellLayout,
    nav_layout: &NavigationViewLayout,
    updater: &crate::updater::ShowcaseUpdater,
    anim_phase: f32,
) {
    let badge_state = updater.active_badge_state(anim_phase);
    if matches!(badge_state, unbound_widgets::UpdateStatusBadgeState::Hidden) {
        return;
    }
    let badge_rect = shell_update_badge_rect(layout, nav_layout);
    let node = target::id(Target::ShellUpdateBadge);
    let desc = unbound_widgets::UpdateStatusBadgeDesc::new(badge_rect, badge_state)
        .with_compact_dot(true)
        .with_z(625);
    let control = canvas.control_state(node, false, false);
    let out = unbound_widgets::emit_update_status_badge(node, &desc, control, &[]);
    canvas.control_output(node, &out);
}

/// 为展厅顶层导航构造方向自适应内容切换宿主描述符（默认采用 `SingleEnter` 单页入场）。
fn build_shell_content_host_desc(
    state: &GalleryState,
    pane_mode: NavigationViewPaneDisplayMode,
) -> ContentTransitionHostDesc {
    let pages: Vec<ContentPageSpec> = PageId::ALL
        .iter()
        .map(|&page| ContentPageSpec::new(page.index() as u64 + 1))
        .collect();
    ContentTransitionHostDesc::navigation(pages, state.active_page.index() as u64 + 1, pane_mode)
        .with_default_mount_policy(MountPolicy::lazy_keep_alive(Some(8)))
}

/// 将当前帧页面转场位移与透明度应用到内容区图元区间（静止态零开销直接跳过）。
fn apply_page_transition_transform(
    primitives: &mut [unbound_gpu::data::GpuPrimitiveInstance],
    transform: PageTransitionTransform,
) {
    if !transform.active {
        return;
    }
    let ox = if transform.offset_x.is_finite() {
        transform.offset_x
    } else {
        0.0
    };
    let oy = if transform.offset_y.is_finite() {
        transform.offset_y
    } else {
        0.0
    };
    let alpha = if transform.opacity.is_finite() {
        transform.opacity.clamp(0.25, 1.0)
    } else {
        1.0
    };
    for prim in primitives {
        prim.local_pos[0] += ox;
        prim.local_pos[1] += oy;
        if alpha < 1.0 {
            let scaled = (prim.opacity() * alpha).clamp(0.0, 1.0);
            prim.z_and_opacity =
                unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), scaled);
        }
    }
}

fn draw_page(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    layout: &ShellLayout,
    page: &PageLayout,
) {
    if matches!(state.active_page, PageId::Settings | PageId::PathPicker) {
        return;
    }
    if state.active_page == PageId::DagTable {
        canvas.begin_clip(layout.content);
        pages::dag_table::draw_dag_table_page(canvas, state, layout.content);
        canvas.end_clip();
        return;
    }
    let palette = *canvas.palette;
    canvas.begin_clip(layout.content);

    match page.template {
        PageTemplate::Landing => {
            pages::home::draw_landing(canvas, state, page.template_body);
        }
        PageTemplate::Inspector => {
            pages::parity_report::draw_inspector(canvas, state, page.template_body);
        }
        PageTemplate::CategoryHub => {
            let title_owned: String;
            let desc_owned: String;
            if let Some(entry) = state
                .active_roadmap
                .and_then(|i| ControlRoadmap::ALL.get(i))
            {
                title_owned = format!("{} [{}]", entry.canonical_name, entry.tier.label());
                desc_owned = format!(
                    "{} · {} · {}",
                    entry.origin.label(),
                    entry.category.label(),
                    entry.origin.reference_url()
                );
            } else if let Some(origin) = state.active_origin {
                let impl_count = WidgetCatalogId::ids_in_origin(origin).count();
                let planned_count = ControlRoadmap::by_origin(origin).count();
                let total_count = impl_count + planned_count;
                title_owned = if state.include_planned_controls {
                    format!("{} ({impl_count}/{total_count})", origin.label())
                } else {
                    format!("{} ({impl_count})", origin.label())
                };
                desc_owned =
                    if state.include_planned_controls && impl_count == 0 && planned_count > 0 {
                        if state.locale.is_zh() {
                            format!(
                                "规划中 {planned_count} 项 · {} · {}", // lang-ok: zh-CN localized planned count
                                origin.default_class().as_str(),
                                origin.reference_url()
                            )
                        } else {
                            format!(
                                "{planned_count} Planned · {} · {}",
                                origin.default_class().as_str(),
                                origin.reference_url()
                            )
                        }
                    } else {
                        format!(
                            "{} · {}",
                            origin.default_class().as_str(),
                            origin.reference_url()
                        )
                    };
            } else if let Some(cat) = state.active_category {
                let impl_count = cat.count();
                let planned_count = ControlRoadmap::by_category(cat).count();
                let total_count = impl_count + planned_count;
                title_owned = if state.include_planned_controls {
                    format!(
                        "{} ({impl_count}/{total_count})",
                        pages::category_localized_label(cat, state.locale)
                    )
                } else {
                    format!(
                        "{} ({impl_count})",
                        pages::category_localized_label(cat, state.locale)
                    )
                };
                desc_owned = pages::category_localized_summary(cat, state.locale).to_string();
            } else {
                let info = page.page.localized_info(state.locale);
                let impl_count = WidgetCatalogId::COUNT;
                let total_count = impl_count + ControlRoadmap::COUNT;
                title_owned = if state.include_planned_controls {
                    format!("{} ({impl_count}/{total_count})", info.short)
                } else {
                    format!("{} ({impl_count})", info.short)
                };
                desc_owned = info.description.to_string();
            }
            canvas.semantic(
                Role::Heading,
                &title_owned,
                Rect::new(
                    page.header.origin.x,
                    page.header.origin.y,
                    page.header.size.x,
                    34.0,
                ),
            );
            canvas.text(
                &title_owned,
                Rect::new(
                    page.header.origin.x,
                    page.header.origin.y,
                    page.header.size.x,
                    38.0,
                ),
                28.0,
                palette.text,
                AlignX::Start,
                AlignY::Top,
            );
            canvas.text_wrapped(
                &desc_owned,
                Rect::new(
                    page.header.origin.x,
                    page.header.origin.y + 40.0,
                    (page.header.size.x * 0.78).min(820.0),
                    40.0,
                ),
                12.5,
                palette.text_muted,
            );
            pages::components::draw_category_hub(canvas, state, page.template_body);
        }
        PageTemplate::Workshop => {
            if page.page == PageId::Components {
                if let Some(comp_id) = state.active_component {
                    let label = pages::component_nav_label_localized(comp_id, state.locale);
                    let cat = comp_id.category();
                    let cat_label = pages::category_localized_label(cat, state.locale);
                    let all_label = PageId::Components.localized_info(state.locale).short;
                    // 面包屑导航条：All Controls / <Category> / <Control>
                    let all_w = canvas.labels.measure(all_label, 12.0).x + 8.0;
                    let all_rect =
                        Rect::new(page.header.origin.x, page.header.origin.y, all_w, 18.0);
                    canvas.text(
                        all_label,
                        all_rect,
                        12.0,
                        palette.primary,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    canvas.control(
                        target::id(Target::ContentNavPage(PageId::Components.index() as u8)),
                        all_rect,
                        Role::Link,
                        all_label,
                        CursorKind::Pointer,
                        false,
                        false,
                    );
                    let sep_x = all_rect.max().x + 4.0;
                    canvas.text(
                        "/",
                        Rect::new(sep_x, page.header.origin.y, 10.0, 18.0),
                        12.0,
                        palette.text_muted,
                        AlignX::Center,
                        AlignY::Center,
                    );
                    let cat_w = canvas.labels.measure(cat_label, 12.0).x + 8.0;
                    let cat_rect = Rect::new(sep_x + 12.0, page.header.origin.y, cat_w, 18.0);
                    canvas.text(
                        cat_label,
                        cat_rect,
                        12.0,
                        palette.primary,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    canvas.control(
                        target::id(Target::ContentNavCategory(cat.index() as u8)),
                        cat_rect,
                        Role::Link,
                        cat_label,
                        CursorKind::Pointer,
                        false,
                        false,
                    );

                    canvas.semantic(
                        Role::Heading,
                        label,
                        Rect::new(
                            page.header.origin.x,
                            page.header.origin.y + 22.0,
                            page.header.size.x,
                            36.0,
                        ),
                    );
                    canvas.text(
                        label,
                        Rect::new(
                            page.header.origin.x,
                            page.header.origin.y + 22.0,
                            page.header.size.x - 140.0,
                            38.0,
                        ),
                        28.0,
                        palette.text,
                        AlignX::Start,
                        AlignY::Top,
                    );
                    let desc = pages::category_localized_summary(cat, state.locale);
                    canvas.text(
                        desc,
                        Rect::new(
                            page.header.origin.x,
                            page.header.origin.y + 62.0,
                            page.header.size.x - 140.0,
                            20.0,
                        ),
                        12.0,
                        palette.text_muted,
                        AlignX::Start,
                        AlignY::Top,
                    );

                    // 顶部出处说明卡：具体 ControlOrigin + 工程对齐层级 + 像素差分策略 + 模块名
                    let origin = comp_id.origin();
                    let class = comp_id.class();
                    let card_rect = Rect::new(
                        page.header.origin.x,
                        page.header.origin.y + 86.0,
                        (page.header.size.x - 140.0).max(360.0),
                        28.0,
                    );
                    canvas.rect(
                        card_rect,
                        4.0,
                        palette.card_bg,
                        palette.card_border,
                        1.0,
                        0.0,
                    );
                    // 将四连胶囊收敛为单行管道元信息文本，降低详情顶栏视觉噪声。
                    let parity_label = if class.participates_in_parity() {
                        "Parity: 1:1 Reference Diff"
                    } else {
                        "Parity: Fluent Rule Audit"
                    };
                    let meta_line = format!(
                        "{}  |  {}  |  {}  |  {}",
                        origin.label(),
                        pages::control_class_badge(class),
                        parity_label,
                        comp_id.module_name(),
                    );
                    canvas.text_elided(
                        &meta_line,
                        Rect::new(
                            card_rect.origin.x + 10.0,
                            card_rect.origin.y,
                            (card_rect.size.x - 20.0).max(40.0),
                            card_rect.size.y,
                        ),
                        12.0,
                        palette.text_muted,
                        AlignX::Start,
                        AlignY::Center,
                    );
                    let starred = state.is_favorite(comp_id);
                    let fav_label = if starred {
                        "★ Favorited"
                    } else {
                        "☆ Favorite"
                    };
                    let fav_w = canvas.labels.measure(fav_label, 12.0).x + 22.0;
                    widgets::button(
                        canvas,
                        target::id(Target::FavoriteToggle(comp_id as u8)),
                        Rect::new(
                            page.header.max().x - fav_w,
                            page.header.origin.y + 24.0,
                            fav_w,
                            30.0,
                        ),
                        fav_label,
                        if starred {
                            widgets::ButtonVariant::Primary
                        } else {
                            widgets::ButtonVariant::Secondary
                        },
                        true,
                    );
                }
            } else {
                let info = page.page.localized_info(state.locale);
                canvas.semantic(
                    Role::Heading,
                    info.title,
                    Rect::new(
                        page.header.origin.x,
                        page.header.origin.y,
                        page.header.size.x,
                        34.0,
                    ),
                );
                canvas.text(
                    info.title,
                    Rect::new(
                        page.header.origin.x,
                        page.header.origin.y,
                        page.header.size.x,
                        38.0,
                    ),
                    30.0,
                    palette.text,
                    AlignX::Start,
                    AlignY::Top,
                );
                canvas.text_wrapped(
                    info.description,
                    Rect::new(
                        page.header.origin.x,
                        page.header.origin.y + 42.0,
                        (page.header.size.x * 0.74).min(820.0),
                        46.0,
                    ),
                    12.5,
                    palette.text_muted,
                );
                if !info.crates.is_empty() {
                    // 页头 crate 元数据退回 L0 管道纯次级文本，禁止套用强调色胶囊。
                    let crates_line = info.crates.join(" | ");
                    canvas.text_elided(
                        &crates_line,
                        Rect::new(
                            page.header.origin.x,
                            page.header.origin.y + 92.0,
                            page.header.size.x,
                            20.0,
                        ),
                        12.0,
                        palette.text_muted,
                        AlignX::Start,
                        AlignY::Center,
                    );
                }
            }

            for card in &page.cards {
                if card.rect.max().y < layout.content.origin.y
                    || card.rect.origin.y > layout.content.max().y
                {
                    continue;
                }
                draw_example(canvas, state, page, card);
            }
        }
    }

    if let Some(bar) = content_scrollbar(layout, page) {
        canvas.rect(bar.track, 3.0, palette.control_track, 0, 0.0, 0.0);
        let thumb_h = bar.thumb_h;
        let t = (state.content_scroll / bar.max_scroll).clamp(0.0, 1.0);
        let thumb = Rect::new(
            bar.track.origin.x,
            bar.track.origin.y + (bar.track.size.y - thumb_h) * t,
            6.0,
            thumb_h,
        );
        canvas.rect(thumb, 3.0, Token::SCROLLBAR_THUMB.raw(), 0, 0.0, 0.0);
        // 整条轨道都是控件：滑块可拖拽，点击轨道可使滑块跳转到该处。
        // 14px 热区比 6px 滚动条更宽以便抓取，且停留在窗口内部，
        // 避免宿主的调整大小边框抢走按压事件。
        //
        canvas.control(
            target::id(Target::ContentScrollbar),
            Rect::new(
                bar.track.origin.x - 4.0,
                bar.track.origin.y,
                12.0,
                bar.track.size.y,
            ),
            Role::ScrollBar,
            "Scroll page",
            CursorKind::Pointer,
            false,
            false,
        );
    }
    canvas.end_clip();
}

fn draw_example(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    page: &PageLayout,
    card: &CardLayout,
) {
    let palette = *canvas.palette;
    let example = &page.page.examples()[card.index];
    let (localized_title, localized_desc) = example.localized_header(state.locale);
    canvas.rect(
        card.rect,
        8.0,
        palette.card_bg,
        palette.card_border,
        1.0,
        4.0,
    );
    canvas.begin_clip(card.rect);
    // 示例卡片 crate 列表退回 L0 右对齐管道纯次级文本，再以左缘约束标题宽度并省略截断。
    let title_x = card.rect.origin.x + 18.0;
    let right_edge = card.rect.max().x - 18.0;
    let crates_line = example.crates.join(" | ");
    let crates_left_x = if crates_line.is_empty() {
        right_edge
    } else {
        let max_crates_w = (right_edge - (card.rect.origin.x + 170.0)).max(0.0);
        let crates_w = canvas
            .labels
            .measure(&crates_line, 12.0)
            .x
            .min(max_crates_w);
        if crates_w > 24.0 {
            let crates_x = right_edge - crates_w;
            canvas.text_elided(
                &crates_line,
                Rect::new(crates_x, card.rect.origin.y + 14.0, crates_w, 18.0),
                12.0,
                palette.text_muted,
                AlignX::End,
                AlignY::Center,
            );
            crates_x
        } else {
            right_edge
        }
    };
    let title_w = (crates_left_x - title_x - 8.0).max(40.0);
    canvas.text_elided(
        localized_title,
        Rect::new(title_x, card.rect.origin.y + 12.0, title_w, 24.0),
        15.0,
        palette.text,
        AlignX::Start,
        AlignY::Top,
    );
    canvas.text_wrapped(
        localized_desc,
        Rect::new(
            card.rect.origin.x + 18.0,
            card.rect.origin.y + 38.0,
            card.rect.size.x - 36.0,
            30.0,
        ),
        12.0,
        palette.text_muted,
    );

    // 实时舞台。
    canvas.rect(
        card.stage,
        4.0,
        palette.stage_bg,
        palette.stage_grid,
        1.0,
        0.0,
    );
    canvas.begin_clip_rounded(card.stage, 4.0);
    let demo_rect = card.stage.inflate(-10.0);
    let knobs = state.knob_values(page.page, card.index, example);
    {
        let mut ctx = DemoCtx {
            canvas: &mut *canvas,
            state,
            page: page.page,
            card: card.index,
            rect: demo_rect,
            knobs: &knobs,
        };
        pages::render_demo(&mut ctx, example.demo);
    }
    canvas.end_clip();

    if !example.knobs.is_empty() {
        canvas.divider(card.knobs.origin.x - 9.0, card.knobs.origin.y, 1.0);
        canvas.text(
            state.t("page.options"),
            Rect::new(
                card.knobs.origin.x,
                card.knobs.origin.y,
                card.knobs.size.x,
                18.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Top,
        );
        for row in &card.knob_rows {
            draw_knob_row(canvas, state, page.page, card.index, example, row, palette);
        }
    }

    draw_code_bar(canvas, state, page, card, example);
    canvas.end_clip();
}

fn draw_knob_row(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    page: PageId,
    card: usize,
    example: &crate::pages::ExampleDef,
    row: &KnobRow,
    palette: Palette,
) {
    let spec = example.knobs[row.index];
    let value = state.knob(page, card, row.index, &spec);
    let node = target::id(Target::Knob(
        page.index() as u8,
        card as u8,
        row.index as u8,
    ));
    let localized_label = spec.localized_label(state.locale);
    match spec {
        KnobSpec::Toggle { .. } => {
            widgets::toggle_switch(
                canvas,
                node,
                row.control,
                localized_label,
                value > 0.5,
                false,
            );
        }
        KnobSpec::CheckBox { .. } => {
            widgets::checkbox(
                canvas,
                node,
                row.control,
                localized_label,
                value > 0.5,
                false,
            );
        }
        KnobSpec::Slider {
            min,
            max,
            step,
            unit,
            ..
        } => {
            canvas.text(
                localized_label,
                row.label.unwrap_or(row.row),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Top,
            );
            let shown = if step < 1.0 {
                format!("{value:.1}{unit}")
            } else {
                format!("{value:.0}{unit}")
            };
            canvas.text(
                &shown,
                Rect::new(row.row.origin.x, row.row.origin.y, row.row.size.x, 16.0),
                12.0,
                palette.primary,
                AlignX::End,
                AlignY::Top,
            );
            widgets::slider(canvas, node, row.control, value, min, max);
            canvas.range(node, row.control, min, max, step);
        }
        KnobSpec::Segmented {
            options,
            default_index,
            ..
        } => {
            canvas.text(
                localized_label,
                row.label.unwrap_or(row.row),
                12.0,
                palette.text_muted,
                AlignX::Start,
                AlignY::Top,
            );
            let ids: Vec<u64> = (0..options.len())
                .map(|option| {
                    target::id(Target::KnobOption(
                        page.index() as u8,
                        card as u8,
                        row.index as u8,
                        option as u8,
                    ))
                })
                .collect();
            let localized_options: Vec<&str> = options
                .iter()
                .map(|opt| KnobSpec::localized_option(opt, state.locale))
                .collect();
            let selected = (value as usize).min(options.len().saturating_sub(1));
            let _ = default_index;
            widgets::segmented(
                canvas,
                &ids,
                row.control,
                &localized_options,
                selected,
                false,
                None,
            );
        }
    }
}

fn draw_code_bar(
    canvas: &mut Canvas<'_>,
    state: &GalleryState,
    page: &PageLayout,
    card: &CardLayout,
    example: &crate::pages::ExampleDef,
) {
    use unbound_widgets::code_block::{CodeBlockDesc, CodeBlockState, emit_code_block};
    use unbound_widgets::collapsible::{CollapsibleDesc, emit_collapsible};

    let palette = *canvas.palette;
    let node = target::id(Target::Code(page.page.index() as u8, card.index as u8));
    let start = canvas.span_start();
    let open = state.code_open(page.page, card.index as u8);
    let bar_label = format!("</>  {}", state.t("page.code_bar"));
    let collapsible_desc = CollapsibleDesc::new(card.code_bar, &bar_label, open);
    let ctrl_state = canvas.control_state(node, false, open);
    let (label_quads, _) = canvas.layout_text(
        &bar_label,
        Rect::new(
            card.code_bar.origin.x + 10.0,
            card.code_bar.origin.y,
            (card.code_bar.size.x - 46.0).max(0.0),
            card.code_bar.size.y,
        ),
        12.0,
        AlignX::Start,
        AlignY::Center,
    );
    let mut collapsible_out = emit_collapsible(node, &collapsible_desc, ctrl_state, &label_quads);
    if let Some(a11y) = collapsible_out.a11y.as_mut() {
        a11y.label = state.t("a11y.code_and_a11y").to_owned();
    }
    canvas.widget_output(WidgetCatalogId::Expander, node, &collapsible_out);
    // 跨度在代码栏处结束：其下方的新面板属于卡片，且无论如何仅在卡片形状变化时出现。
    canvas.record_span(node, start);

    if let Some(panel) = card.code_panel {
        let code_height = (panel.size.y - 22.0).max(24.0);
        let code_rect = Rect::new(panel.origin.x, panel.origin.y, panel.size.x, code_height);
        let snippet: String = example.code.lines().take(12).collect::<Vec<_>>().join(
            "
",
        );
        let mut code_desc = CodeBlockDesc::new(code_rect, snippet, "rust");
        code_desc.copyable = false;

        let mut code_quads: Vec<unbound_text::GlyphQuad> = Vec::new();
        let gutter = code_desc.gutter_rect();
        let code_area = code_desc.code_rect();
        for (line_index, line) in example.code.lines().take(12).enumerate() {
            let line_y = code_rect.origin.y + 6.0 + line_index as f32 * 15.0;
            let (num_quads, _) = canvas.layout_text(
                &format!("{:>2}", line_index + 1),
                Rect::new(
                    gutter.origin.x + 4.0,
                    line_y,
                    (gutter.size.x - 10.0).max(16.0),
                    14.0,
                ),
                12.0,
                AlignX::End,
                AlignY::Top,
            );
            code_quads.extend(num_quads);
            let (src_quads, _) = canvas.layout_text(
                line,
                Rect::new(
                    code_area.origin.x + 10.0,
                    line_y,
                    (code_area.size.x - 16.0).max(0.0),
                    14.0,
                ),
                12.0,
                AlignX::Start,
                AlignY::Top,
            );
            code_quads.extend(src_quads);
        }
        let mut code_out = emit_code_block(
            0,
            &code_desc,
            &CodeBlockState::new(),
            &code_quads,
            ControlState::default(),
        );
        code_out.a11y = None;
        canvas.begin_clip(panel);
        canvas.widget_output(WidgetCatalogId::CodeBlock, 0, &code_out);
        canvas.text(
            &format!("a11y · {}", example.a11y),
            Rect::new(
                panel.origin.x + 12.0,
                panel.max().y - 18.0,
                (panel.size.x - 24.0).max(0.0),
                14.0,
            ),
            12.0,
            palette.text_muted,
            AlignX::Start,
            AlignY::Top,
        );
        canvas.end_clip();
    }
}

fn hud_rect(layout: &ShellLayout) -> Option<Rect> {
    if layout.content.size.x < 560.0 {
        return None;
    }
    Some(Rect::new(
        layout.content.max().x - 232.0,
        layout.content.max().y - 168.0,
        218.0,
        148.0,
    ))
}

fn hud_colors(dark: bool) -> ([u8; 3], [u8; 3]) {
    if dark {
        ([220, 227, 242], [8, 10, 14])
    } else {
        ([28, 30, 38], [255, 255, 255])
    }
}

fn draw_hud(canvas: &mut Canvas<'_>, state: &GalleryState, layout: &ShellLayout, cards: usize) {
    if !state.show_hud {
        return;
    }
    let Some(rect) = hud_rect(layout) else {
        return;
    };
    let mut snapshot = state.perf.snapshot().clone();
    // 若尚无真实 GPU 提交帧（例如无头单帧截图），回填当前场景图元与字形计数。
    if snapshot.submitted_primitives == 0 {
        snapshot.submitted_primitives = canvas.scene.primitives.len() as u32;
        snapshot.visible_primitives = snapshot.submitted_primitives;
    }
    if snapshot.glyph_count == 0 {
        snapshot.glyph_count = canvas.glyph_count() as u32;
    }
    snapshot.fps_limit = state.fps_limit;
    snapshot
        .custom_metrics
        .push(unbound_widgets::CustomMetric::new(
            "Cards",
            cards.to_string(),
        ));

    let mode = state.perf.monitor_state.mode;
    let corner = state.perf.monitor_state.corner;
    let desc =
        unbound_widgets::PerformanceMonitorDesc::floating(layout.content, corner, mode, snapshot)
            .with_metric(state.perf.monitor_state.metric)
            .with_paused(state.perf.monitor_state.paused)
            .with_acrylic(if crate::theme::is_dark(state.theme) {
                unbound_widgets::AcrylicPreset::Transient
            } else {
                unbound_widgets::AcrylicPreset::Pane
            });
    let _ = rect;
    let node = target::id(Target::HudOverlay);
    let control = canvas.control_state(node, false, false);
    let output = unbound_widgets::emit_performance_monitor_with_shaper(
        node,
        &desc,
        control,
        |text, r, size, _weight, ax, ay| {
            let align_x = match ax {
                unbound_widgets::AlignX::Left => AlignX::Start,
                unbound_widgets::AlignX::Center => AlignX::Center,
                unbound_widgets::AlignX::Right => AlignX::End,
            };
            let align_y = match ay {
                unbound_widgets::AlignY::Top => AlignY::Top,
                unbound_widgets::AlignY::Middle => AlignY::Center,
                unbound_widgets::AlignY::Bottom => AlignY::Bottom,
            };
            canvas.layout_text(text, r, size, align_x, align_y).0
        },
    );
    canvas.widget_output(
        unbound_widgets::WidgetCatalogId::PerformanceMonitor,
        node,
        &output,
    );
}

fn emit_showcase_search_box(
    canvas: &mut Canvas<'_>,
    state: &mut GalleryState,
    desc: &SearchBoxDesc,
    viewport: Rect,
    atlas_clock: u64,
) -> WidgetOutput {
    let search_node = target::id(Target::Search);
    let search = desc.rect;
    let focused = state.search.focused;
    let font_size = desc.font_size;
    let text_x = search.origin.x + 36.0;
    let right_reserved = if !state.search.edit.text().is_empty() {
        34.0
    } else if desc.shortcut_badge.is_some() {
        62.0
    } else {
        12.0
    };
    let view_width = (search.size.x - 36.0 - right_reserved).max(24.0);
    state.set_editor_view(EditorId::Search, view_width);

    let line = Rect::new(
        text_x,
        search.origin.y + 6.0,
        view_width,
        (search.size.y - 12.0).max(8.0),
    );
    let text = state.search.edit.text().to_owned();
    let scroll = state.search.edit.scroll_x();
    let display_text = if text.is_empty() {
        desc.placeholder.as_str()
    } else {
        text.as_str()
    };
    let text_width = canvas
        .labels
        .measure(display_text, font_size)
        .x
        .max(view_width);
    let text_rect = Rect::new(text_x - scroll, search.origin.y, text_width, search.size.y);
    let (raw_input_glyphs, _) = canvas.layout_text(
        display_text,
        text_rect,
        font_size,
        AlignX::Start,
        AlignY::Center,
    );
    let input_glyphs: Vec<unbound_text::GlyphQuad> = raw_input_glyphs
        .into_iter()
        .filter(|quad| {
            quad.rect.max().x >= text_x - 1.0 && quad.rect.origin.x <= text_x + view_width + 1.0
        })
        .collect();

    let selection = if focused {
        crate::editor::selection_span(canvas.labels, &state.search.edit, font_size).map(
            |(from, to)| {
                let x0 = (line.origin.x + from - scroll).max(text_x);
                let x1 = (line.origin.x + to - scroll).min(text_x + view_width);
                Rect::new(x0, line.origin.y, (x1 - x0).max(1.0), line.size.y)
            },
        )
    } else {
        None
    };
    let caret_pos_x = text_x - scroll
        + crate::editor::caret_x(canvas.labels, &text, state.search.edit.cursor(), font_size);
    if focused {
        state.set_ime_anchor(Vec2::new(caret_pos_x, search.max().y));
    }
    let caret_rect = Rect::new(
        caret_pos_x.clamp(text_x, text_x + view_width),
        line.origin.y,
        1.0,
        line.size.y,
    );
    let preedit_rect =
        crate::editor::preedit_underline(canvas.labels, &state.search.edit, font_size, text_rect);

    let mut row_colored_glyphs: Vec<Vec<ColoredGlyphQuad>> = Vec::new();
    let mut row_decorations: Vec<Vec<SpanDecoration>> = Vec::new();
    if desc.mode == SearchBoxMode::DropdownSuggest && state.search.open {
        let resolved: Vec<ResolvedSearchItem> = state.search.inner.resolve_items(desc);
        let row_h = desc.row_height.max(1.0);
        let total_content_height = resolved.len() as f32 * row_h;
        let single_row_h = row_h + SEARCH_BOX_POPUP_PADDING * 2.0;
        let natural_popup_height =
            (total_content_height + SEARCH_BOX_POPUP_PADDING * 2.0).max(single_row_h);
        let popup_height = natural_popup_height;
        let min_popup_height = (row_h * 3.0 + SEARCH_BOX_POPUP_PADDING * 2.0).min(popup_height);
        let popup_width = desc.rect.width().max(desc.min_popup_width);
        let placed: unbound_widgets::PlacedPopup = unbound_widgets::place_adaptive_popup(
            desc.rect,
            Vec2::new(popup_width, popup_height),
            Vec2::new(popup_width, min_popup_height),
            viewport,
            Placement::BottomStart,
            unbound_widgets::TOOLTIP_VIEWPORT_MARGIN,
        );
        let list_viewport = Rect::new(
            placed.rect.origin.x + SEARCH_BOX_POPUP_PADDING,
            placed.rect.origin.y + SEARCH_BOX_POPUP_PADDING,
            (placed.rect.width() - SEARCH_BOX_POPUP_PADDING * 2.0).max(0.0),
            (placed.rect.height() - SEARCH_BOX_POPUP_PADDING * 2.0).max(0.0),
        );
        let max_scroll = (total_content_height - list_viewport.height()).max(0.0);
        let scroll_y = state.search.scroll_offset_y.clamp(0.0, max_scroll);
        let first_visible = (scroll_y / row_h).floor().max(0.0) as usize;
        let visible_slots =
            ((list_viewport.height() / row_h).ceil().max(0.0) as usize).saturating_add(1);
        let last_visible = first_visible
            .saturating_add(visible_slots)
            .min(resolved.len());

        let mut text_ctx = canvas.text_ctx(atlas_clock);
        for (idx, entry) in resolved
            .iter()
            .enumerate()
            .take(last_visible)
            .skip(first_visible)
        {
            if !entry.item.kind.is_interactive() {
                row_colored_glyphs.push(Vec::new());
                row_decorations.push(Vec::new());
                continue;
            }
            let y = list_viewport.origin.y + idx as f32 * row_h - scroll_y;
            let row_rect = Rect::new(list_viewport.origin.x, y, list_viewport.width(), row_h);
            let mut text_left = row_rect.origin.x + 8.0;
            if entry.item.leading_icon.is_some() {
                text_left += 22.0;
            }
            let text_rect = Rect::new(
                text_left,
                row_rect.origin.y,
                (row_rect.max().x - text_left - if entry.is_history { 28.0 } else { 8.0 }).max(0.0),
                row_h,
            );
            let rich_desc = build_search_row_rich_text(text_rect, entry, font_size, 2);
            let (colored_quads, decorations) = text_ctx.shape_rich_line(&rich_desc);
            row_colored_glyphs.push(colored_quads);
            row_decorations.push(decorations);
        }
    }

    let visual = SearchBoxVisual {
        text_visual: unbound_widgets::text_input::TextInputVisual {
            caret: caret_rect,
            selection,
            preedit: preedit_rect,
            caret_visible: state.search.caret_visible(),
        },
        input_glyphs: &input_glyphs,
        ghost_glyphs: &[],
        shortcut_glyphs: &[],
        validation_glyphs: &[],
        row_colored_glyphs: &row_colored_glyphs,
        row_decorations: &row_decorations,
    };

    let control = canvas.control_state(search_node, desc.disabled, false);
    let mut output = emit_search_box_with_shaper(
        search_node,
        desc,
        &mut state.search.inner,
        control,
        viewport,
        &visual,
        |text, origin, size| canvas.labels.layout(text, origin, size),
    );
    let overlays = core::mem::take(&mut output.overlays);
    let scroll_areas = core::mem::take(&mut output.scroll_areas);
    canvas.control_output(search_node, &output);
    output.overlays = overlays;
    output.scroll_areas = scroll_areas;
    output
}

fn emit_showcase_search_overlay(
    canvas: &mut Canvas<'_>,
    state: &mut GalleryState,
    desc: &SearchBoxDesc,
    layout: &ShellLayout,
    overlay: Option<OverlaySurface>,
) -> Option<Rect> {
    let mut overlay = overlay?;
    let resolved = state.search.inner.resolve_items(desc);
    let row_h = desc.row_height.max(1.0);
    let orig_bounds = overlay.bounds;
    let list_viewport = Rect::new(
        orig_bounds.origin.x + SEARCH_BOX_POPUP_PADDING,
        orig_bounds.origin.y + SEARCH_BOX_POPUP_PADDING,
        (orig_bounds.width() - SEARCH_BOX_POPUP_PADDING * 2.0).max(0.0),
        (orig_bounds.height() - SEARCH_BOX_POPUP_PADDING * 2.0).max(0.0),
    );
    let scroll_y = state.search.scroll_offset_y;
    let first_visible = (scroll_y / row_h).floor().max(0.0) as usize;
    let visible_slots =
        ((list_viewport.height() / row_h).ceil().max(0.0) as usize).saturating_add(1);
    let last_visible = first_visible
        .saturating_add(visible_slots)
        .min(resolved.len());

    // 为分组标题行与条目的副标题补充文本塑形图元（遵循主题 Token），并归属到列表视口裁剪节点避免覆盖底部栏。
    let extra_list_prim_start = overlay.primitives.len();
    for (idx, entry) in resolved
        .iter()
        .enumerate()
        .take(last_visible)
        .skip(first_visible)
    {
        let y = list_viewport.origin.y + idx as f32 * row_h - scroll_y;
        let row_rect = Rect::new(list_viewport.origin.x, y, list_viewport.width(), row_h);
        if entry.item.kind == SearchItemKind::GroupHeader {
            let header_rect = Rect::new(
                row_rect.origin.x + 10.0,
                row_rect.origin.y,
                (row_rect.width() - 20.0).max(0.0),
                row_h,
            );
            let (quads, _) = canvas.layout_text_styled(
                &entry.item.title,
                header_rect,
                &TextStyle::sized(12.0),
                AlignX::Start,
                AlignY::Center,
            );
            emit_glyphs(
                &quads,
                Token::TEXT_SECONDARY,
                2,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
        } else if let Some(subtitle) = entry.item.subtitle.as_deref() {
            let right_pad = if entry.is_history { 32.0 } else { 10.0 };
            let sub_w = (row_rect.width() * 0.42 - right_pad).max(0.0);
            if sub_w > 24.0 {
                let sub_rect = Rect::new(
                    row_rect.max().x - right_pad - sub_w,
                    row_rect.origin.y,
                    sub_w,
                    row_h,
                );
                let (quads, _) = canvas.layout_text_styled(
                    subtitle,
                    sub_rect,
                    &TextStyle::sized(12.0),
                    AlignX::End,
                    AlignY::Center,
                );
                emit_glyphs(
                    &quads,
                    Token::TEXT_SECONDARY,
                    2,
                    &mut overlay.primitives,
                    &mut overlay.payloads,
                );
            }
        }
    }

    if !overlay.clips.is_empty() {
        for prim in &mut overlay.primitives[extra_list_prim_start..] {
            if prim.clip_idx == unbound_gpu::CLIP_NONE {
                prim.clip_idx = 0;
            }
        }
    }

    // 扩展浮层底部栏：展示结果计数、MRU 清空按钮（空查询且有历史时）与快捷键提示。
    let footer_h =
        if orig_bounds.max().y + SEARCH_OVERLAY_FOOTER_HEIGHT <= layout.viewport.max().y - 4.0 {
            SEARCH_OVERLAY_FOOTER_HEIGHT
        } else {
            0.0
        };
    if footer_h > 0.0 {
        // 浮层底板与描边由 `overlay.surface_chrome` 持有（不在 `overlay.primitives[0..2]`）；
        // 此处仅扩展 `surface_chrome.rect`，避免误拉伸首行选中底板与 3×16px 左侧指示条覆盖第二行。
        overlay.bounds.size.y += footer_h;
        if let Some(chrome) = overlay.surface_chrome.as_mut() {
            chrome.rect.size.y += footer_h;
        }
        let footer_rect = Rect::new(
            orig_bounds.origin.x,
            orig_bounds.max().y,
            orig_bounds.width(),
            footer_h,
        );
        overlay.primitives.push(surface(
            Rect::new(
                footer_rect.origin.x + 8.0,
                footer_rect.origin.y,
                (footer_rect.width() - 16.0).max(0.0),
                1.0,
            ),
            0.0,
            Token::DIVIDER,
            2,
        ));
        let query_empty = state.search.text().trim().is_empty();
        let interactive_count = resolved
            .iter()
            .filter(|entry| entry.item.kind.is_interactive())
            .count();
        let count_label = if query_empty {
            let hist_count = state.search.history.len();
            format!("{hist_count} recent · {interactive_count} items")
        } else {
            format!("{interactive_count} results")
        };
        let count_rect = Rect::new(
            footer_rect.origin.x + 10.0,
            footer_rect.origin.y,
            150.0,
            footer_h,
        );
        let (count_quads, _) = canvas.layout_text_styled(
            &count_label,
            count_rect,
            &TextStyle::sized(12.0),
            AlignX::Start,
            AlignY::Center,
        );
        emit_glyphs(
            &count_quads,
            Token::TEXT_SECONDARY,
            3,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );

        if query_empty && !state.search.history.is_empty() {
            let clear_label = "Clear history";
            let clear_w = canvas.labels.measure(clear_label, 12.0).x + 12.0;
            let clear_rect = Rect::new(
                count_rect.origin.x + canvas.labels.measure(&count_label, 12.0).x + 12.0,
                footer_rect.origin.y + 4.0,
                clear_w,
                footer_h - 8.0,
            );
            let clear_hovered = canvas.visual(SEARCH_CLEAR_HISTORY_NODE, false).is_hovered();
            overlay.primitives.push(surface(
                clear_rect,
                4.0,
                if clear_hovered {
                    Token::CONTROL_HOVER
                } else {
                    Token::CONTROL_FILL
                },
                2,
            ));
            let (clear_quads, _) = canvas.layout_text_styled(
                clear_label,
                clear_rect,
                &TextStyle::sized(12.0),
                AlignX::Center,
                AlignY::Center,
            );
            emit_glyphs(
                &clear_quads,
                Token::PRIMARY,
                3,
                &mut overlay.primitives,
                &mut overlay.payloads,
            );
            overlay.with_sub_control(
                SEARCH_CLEAR_HISTORY_NODE,
                unbound_input::HitRegion::new(
                    SEARCH_CLEAR_HISTORY_NODE,
                    unbound_input::HitLayer::TransientPopup,
                    3,
                    clear_rect,
                )
                .with_cursor(CursorKind::Pointer),
                unbound_a11y::A11yNode::new(Role::Button, "Clear search history", clear_rect)
                    .clickable(),
                true,
            );
        }

        let hint_rect = Rect::new(
            footer_rect.origin.x + 120.0,
            footer_rect.origin.y,
            (footer_rect.width() - 130.0).max(0.0),
            footer_h,
        );
        let (hint_quads, _) = canvas.layout_text_styled(
            "Up/Down Move · Enter Open · Esc Close",
            hint_rect,
            &TextStyle::sized(12.0),
            AlignX::End,
            AlignY::Center,
        );
        emit_glyphs(
            &hint_quads,
            Token::TEXT_SECONDARY,
            3,
            &mut overlay.primitives,
            &mut overlay.payloads,
        );
    }

    let final_bounds = overlay.bounds;
    let portal_hits = overlay
        .hits
        .into_iter()
        .map(|mut hit| {
            hit.layer = unbound_input::HitLayer::TransientPopup;
            hit
        })
        .collect();
    let overlay_out = WidgetOutput {
        primitives: overlay.primitives,
        payloads: overlay.payloads,
        clips: overlay.clips,
        hit: None,
        sub_hits: portal_hits,
        scroll_areas: Default::default(),
        a11y: None,
        sub_a11y: overlay.a11y.into_iter().collect(),
        focusable: false,
        focus_emits: overlay.focus_emits.into_iter().collect(),
        focus_contract: None,
        text_input_mode: unbound_input::TextInputMode::None,
        overlays: Default::default(),
        transforms: Vec::new(),
        pass_layer: Default::default(),
        icons: overlay.icons,
        surfaces: overlay.surface_chrome.into_iter().collect(),
        inspector_params: Vec::new(),
        outset_outlines: Vec::new(),
        concentric_prim_fallbacks: overlay.concentric_prim_fallbacks,
        concentric_outer: None,
        focus_visual: None,
    };
    if overlay.clip_to_bounds {
        canvas.begin_clip(final_bounds);
        canvas.control_output(0, &overlay_out);
        canvas.end_clip();
    } else {
        canvas.control_output(0, &overlay_out);
    }
    Some(final_bounds)
}

// ---------------------------------------------------------------------------
// 上传
// ---------------------------------------------------------------------------

/// 两个场景之间的 diff。
///
/// 控件层拥有该算法；外壳仅知晓其场景的*形状*，即图元所索引的各个表。
///
fn diff_scenes(previous: &gallery::Gallery, current: &gallery::Gallery) -> SceneDiff {
    let structure_changed = previous.transforms != current.transforms
        || previous.clips != current.clips
        || previous.payloads != current.payloads;
    diff_primitives(&previous.primitives, &current.primitives, structure_changed)
}

/// 将 `incoming` 合并到 `pending` 中，合并重叠或相邻的区间。
///
/// 上传路径为每个范围暂存一段连续切片，若仅做每次重建 diff 的并集，
/// 可能会把同一个图元暂存两次。
fn merge_ranges(pending: &mut Vec<(u32, u32)>, incoming: Vec<(u32, u32)>) {
    pending.extend(incoming);
    pending.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(pending.len());
    for (start, end) in pending.drain(..) {
        if start >= end {
            continue;
        }
        match merged.last_mut() {
            Some((_, last_end)) if start <= *last_end => *last_end = (*last_end).max(end),
            _ => merged.push((start, end)),
        }
    }
    *pending = merged;
}
