//! 应用运行时（`AppRuntime`）核心生命周期、事件循环与渲染提交。

mod devtools;
mod focus;
pub(crate) mod helpers;
mod input;
mod overlay;
mod scroll;
mod window;

pub(crate) use helpers::{
    NavSidebarIconWidget, build_vram_readback_request_for_resource,
    context_menu_quick_action_phases, context_menu_row_phases, extract_platform_window_handles,
    normalize_monitor_id, primitive_screen_damage_rect, push_resolved_widget_output,
    push_resolved_widget_output_with_owner, resolve_menu_item_icons, resolve_quick_action_icons,
    resolve_widget_output_icons, scrollbar_is_hovered, scrollbar_thumb_rect_for,
    scrollbar_track_rect_for,
};
pub use helpers::{rasterize_drag_snapshot_composite, resolve_widget_icon};

use crate::ActiveAddressBarOverlay;
use crate::ActiveContentAnimations;
use crate::ActiveSearchBoxOverlay;
use crate::ActiveSelectPopup;
use crate::AnimationDemand;
use crate::AnimationDemandTracker;
use crate::AppContext;
use crate::AppEvent;
use crate::AppKey;
use crate::CaptureRequest;
use crate::DataDragRequest;
use crate::DirtyFlags;
use crate::EdgeAutoScrollLease;
use crate::ErasedUiWidget;
use crate::InspectDiagnostic;
use crate::ItemReorderDragRequest;
use crate::LogicalViewportArea;
use crate::ManagedTooltipState;
use crate::MarqueeDragRequest;
use crate::Modifiers;
use crate::PendingSelectCommit;
use crate::PendingWidget;
use crate::ROOT;
use crate::SelectOptionClickOutcome;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::TabSubHit;
use crate::TreeViewScrollSync;
use crate::ViewBuilder;
use crate::ViewContext;
use crate::WidgetSpec;
use crate::appearance::AppearanceIntent;
use crate::apply_font_families_to_engine;
use crate::assets::AssetHub;
use crate::assets::ExternalTextureHandle;
use crate::assets::ExternalTextureOp;
use crate::assets::ManagedExternalTextureOp;
use crate::assets::TextureBlurRequest;
use crate::auto_scroll_cursor;
use crate::bc7_assets::Bc7GpuOp;
use crate::canvas_camera::CanvasCamera2D;
use crate::caret_blink::CaretBlinkController;
use crate::clipboard_screenshot::ClipboardScreenshotError;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::clipboard_screenshot::PendingClipboardScreenshot;
use crate::collapsible_split_pane::CollapsiblePaneRuntimeState;
use crate::collapsible_split_pane::CollapsiblePaneSettledCallback;
use crate::content_shield::DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS;
use crate::content_transition::ContentTransitionHostState;
use crate::content_transition::LoadingScopeState;
use crate::devtools_input_host;
use crate::dialogs;
use crate::external_drag_probe;
use crate::external_drag_probe::DeferredExternalDropValidation;
use crate::external_drag_probe::DragHudCarrier;
use crate::external_drag_probe::ExternalDragHudContext;
use crate::external_drag_probe::ExternalDragHudOverride;
use crate::external_drag_probe::ExternalDragProbeHandle;
use crate::external_drag_probe::ExternalDragProbeSnapshot;
use crate::external_drag_probe::MANAGED_EXTERNAL_DRAG_HUD_KEY;
use crate::external_drag_probe::build_external_drop_hint_from_payload;
use crate::external_drag_probe::extract_path_display_name;
use crate::external_drag_probe::extract_url_summary;
use crate::external_drag_probe::resolve_drag_hud_carrier;
use crate::form::FormBindingStore;
use crate::form::WidgetValue;
use crate::i18n::LayoutDirection;
use crate::inspector;
use crate::inspector::EventTrace;
use crate::inspector::Inspector;
use crate::key_scope::KeyScope;
use crate::keyboard_dispatch;
use crate::layout_pending;
use crate::local_hover::LocalHoverState;
use crate::memo::MemoStats;
use crate::memo::ViewMemoCache;
use crate::millis;
use crate::mix_key;
use crate::overlay_manager::OverlayManager;
use crate::panel_stack::PanelStackRuntimeState;
use crate::path_picker_drop::PathPickerDropEvaluation;
use crate::path_picker_drop::PathPickerDropOutcome;
use crate::path_picker_drop::PathPickerDropTargetInfo;
use crate::path_picker_drop::PathPickerDropTargetSnapshot;
use crate::path_picker_drop::PathPickerDropTargetsHandle;
use crate::path_picker_drop::PathPickerOverlayLayer;
use crate::performance::FrameTelemetryInput;
use crate::performance::MANAGED_PERF_MONITOR_KEY;
use crate::performance::PerformanceCollector;
use crate::performance::is_perf_monitor_focus_id;
use crate::performance::is_perf_monitor_key;
use crate::persistence::AxisDesiredSize;
use crate::persistence::PersistedPanelStackState;
use crate::persistence::PersistedUiStateSnapshot;
use crate::persistence::ScrollPersistenceManager;
use crate::presence::DynamicSplitPanesRuntimeState;
use crate::presence::PresenceRuntimeState;
use crate::presence::TransitionScopeContext;
use crate::render_capture_store::RenderCaptureStore;
use crate::resizable_popup::PopupResizeReset;
use crate::resizable_popup::PopupResizeSession;
use crate::resizable_popup::ResizableSpec;
use crate::scale_osd::MANAGED_SCALE_OSD_KEY;
use crate::scale_osd::ScaleOsdFrame;
use crate::scale_text_style;
use crate::scheduler::AppWaker;
use crate::scheduler::TimerQueue;
use crate::settings::select_popup_key;
use crate::snapshot_cache_pool::ActivePreviewCaptureScheduler;
use crate::snapshot_cache_pool::ActivePreviewCaptureTarget;
use crate::snapshot_cache_pool::PostFrameRoiCaptureTicket;
use crate::snapshot_cache_pool::ResolvedPreviewTexture;
use crate::snapshot_cache_pool::SnapshotCacheKey;
use crate::snapshot_cache_pool::SnapshotCachePool;
use crate::snapshot_cache_pool::WindowSnapshotPoolBinding;
use crate::snapshot_cache_pool::WindowSnapshotSyncReport;
use crate::snapshot_cache_pool::dpi_scale_to_bucket;
use crate::snapshot_cache_pool::viewport_to_bucket;
use crate::state_store::LifecycleEvent;
use crate::state_store::WidgetStateStore;
use crate::telemetry::AllocatorStatsProvider;
use crate::telemetry::FrameworkRamBreakdown;
use crate::telemetry::RamLedger;
use crate::telemetry::VramLedgerSnapshot;
use crate::telemetry::collect_ram_ledger;
use crate::text_copy_fallback;
use crate::text_copy_fallback::{
    BUILTIN_COPY_TEXT_MENU_ID, BUILTIN_CUT_TEXT_MENU_ID, BUILTIN_PASTE_TEXT_MENU_ID,
    BUILTIN_SELECT_ALL_MENU_ID,
};
use crate::tile_assets::TileAtlasOp;
use crate::tray::ManagedTrayHost;
use crate::tray::TrayCustomMenuRequest;
use crate::tray::TrayMenuPresentationOutcome;
use crate::tray::TrayMenuPresentationPolicy;
use crate::tray::TrayMenuRequestId;
use crate::ui_state_scope::UiStateScope;
use crate::video::VideoSurfaceOp;
use crate::window_content_overlay::WindowContentOverlayState;
use accesskit::Role;
use crossbeam_channel::Receiver;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
use unbound_a11y::A11yAction;
use unbound_a11y::SemanticIntent;
use unbound_a11y::SemanticRegion;
use unbound_a11y::SemanticRegionSpace;
use unbound_abi::Edges;
use unbound_abi::LayerTier;
use unbound_abi::NodeFlags;
use unbound_abi::RawNodeDesc;
use unbound_anim::MotionPolicy;
use unbound_gpu::VideoUploadTier;
use unbound_gpu::atlas::AtlasUpload;
use unbound_gpu::data::GpuClipNode;
use unbound_gpu::data::GpuPayload;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::GpuTransform;
use unbound_gpu::data::PrimType;
use unbound_input::CommandId;
use unbound_input::CommandMeta;
use unbound_input::CommandRegistry;
use unbound_input::CommandSource;
use unbound_input::CursorKind;
use unbound_input::EffectiveBinding;
use unbound_input::FocusManager;
use unbound_input::InputChord;
use unbound_input::InputSequence;
use unbound_input::KeymapOverrides;
use unbound_input::MouseButton;
use unbound_input::PointerButton;
use unbound_input::PointerTargetContext;
use unbound_input::Router;
use unbound_input::ShortcutConflict;
use unbound_input::ShortcutContextStack;
use unbound_input::ShortcutEngine;
use unbound_input::ShortcutInputEvent;
use unbound_input::TriggerPhase;
use unbound_input::detect_conflicts;
use unbound_input::is_forbidden_global_left_click;
use unbound_input::{F6Result, FocusCause, FocusId, ScopeId};
use unbound_layout::LayoutEngine;
use unbound_layout::LayoutStats;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_platform::WindowBackdropMaterial;
use unbound_platform::WindowRegion;
use unbound_platform::{ClipboardProvider, SystemSessionEvent};
use unbound_text::GlyphCache;
use unbound_text::TextEngine;
use unbound_theme::ThemeKind;
use unbound_widgets::BackdropRequest;
use unbound_widgets::ControlState;
use unbound_widgets::CpuStageTiming;
use unbound_widgets::LayerTierOverflowRecord;
use unbound_widgets::PerformanceMonitorDesc;
use unbound_widgets::PersistedReorderLayout;
use unbound_widgets::SKELETON_PERIOD;
use unbound_widgets::SanitizeConfig;
use unbound_widgets::SceneCollector;
use unbound_widgets::diff::SceneDiff;
use unbound_widgets::diff::diff_primitives_with_damage;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::DragConflict;
use unbound_workspace::DragEntryKind;
use unbound_workspace::DragGuardPhase;
use unbound_workspace::DragGuardProfile;
use unbound_workspace::DragPathEntry;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DragSessionArbitrator;
use unbound_workspace::DropCommitGrant;
use unbound_workspace::DropCommitVerdict;
use unbound_workspace::DropEffect;
use unbound_workspace::DropResponse;
use unbound_workspace::DropSafetyClass;
use unbound_workspace::DropTargetId;
use unbound_workspace::GlobalDragState;
use unbound_world::NodeId;
use unbound_world::UiWorld;

/// 应用契约。
///
/// 该 trait 刻意保持极简：输入状态、输入事件、输出图元。
/// 窗口化外壳、无头测试与 showcase 均驱动完全相同的三个方法。
///
/// 布局求解完成后向 [`Application::on_after_layout`] 暴露的只读几何查询视图。
/// 校验子热区缓存条目是否属于当前布局修订号，避免跨帧残留矩形被误读。
#[inline]
pub(crate) fn live_sub_widget_rect(
    sub_widget_rects: &FxHashMap<u64, (Rect, u64)>,
    layout_revision: u64,
    key: u64,
) -> Option<Rect> {
    sub_widget_rects
        .get(&key)
        .and_then(|&(rect, rev)| (rev == layout_revision).then_some(rect))
}

pub struct LayoutQuery<'a> {
    pub(crate) mounted_widgets: &'a FxHashMap<u64, (Rect, Arc<dyn ErasedUiWidget>)>,
    pub(crate) sub_widget_rects: &'a FxHashMap<u64, (Rect, u64)>,
    pub(crate) layout_revision: u64,
    pub(crate) node_keys: &'a FxHashMap<u64, NodeId>,
    pub(crate) world: &'a UiWorld,
    pub(crate) viewport: Vec2,
    pub(crate) widget_state: &'a Rc<RefCell<WidgetStateStore>>,
}

impl LayoutQuery<'_> {
    /// 查询本帧刚完成布局求解的控件世界矩形（按声明键索引）。
    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        self.mounted_widgets
            .get(&key)
            .map(|(rect, _)| *rect)
            .or_else(|| live_sub_widget_rect(self.sub_widget_rects, self.layout_revision, key))
            .or_else(|| {
                self.node_keys
                    .get(&key)
                    .and_then(|node| self.world.get(*node))
                    .map(|node| node.world_rect)
            })
    }

    /// 返回当前逻辑视口尺寸（dp）。
    #[must_use]
    pub const fn viewport(&self) -> Vec2 {
        self.viewport
    }

    /// 返回当前逻辑视口矩形（`(0, 0, width, height)`）。
    #[must_use]
    pub fn viewport_rect(&self) -> Rect {
        Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y)
    }

    /// 查询指定滚动容器当前的滚动偏移。
    #[must_use]
    pub fn scroll_offset(&self, key: u64) -> Vec2 {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(key)
            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset)
    }
}

pub trait Application {
    /// 应用状态类型。
    type State: 'static;

    /// 构建初始状态。
    fn init(&mut self, ctx: &mut AppContext) -> Self::State;

    /// 归约单个已解析事件。
    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome;

    /// 响应局部状态键的生命周期转换。
    ///
    /// 在视图构建之后运行，此时运行时已知晓哪些键出现或消失以及键盘焦点何时移动。
    /// 返回需要重建的标志将为下一帧安排重建。
    ///
    fn lifecycle(&mut self, _state: &mut Self::State, _event: LifecycleEvent) -> DirtyFlags {
        DirtyFlags::NONE
    }

    /// 为当前状态发射场景。
    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>);

    /// 自定义绘制界面缩放浮层（`ScaleOsd`）外观的可选钩子（ADR-0081）。
    ///
    /// 当运行时托管的缩放浮层可见或处于淡出阶段时调用；应用可根据只读快照 [`ScaleOsdFrame`]
    /// 通过 `view` 接管视觉绘制并返回 `true`。默认返回 `false`，由运行时自动渲染标准居中反缩放亚克力胶囊。
    fn draw_scale_osd(
        &mut self,
        _state: &Self::State,
        _frame: &ScaleOsdFrame,
        _view: &mut ViewBuilder<'_>,
    ) -> bool {
        false
    }

    /// 外部拖入托管 HUD 的宿主覆写钩子。
    ///
    /// 当运行时收到外部拖入事件并自动托管渲染 Fluent 毛玻璃拖拽 HUD 时调用；
    /// 宿主可按当前业务落点覆写目标区域文案、拒绝原因、操作效果，或抑制框架默认 HUD。
    fn override_external_drag_hud(
        &mut self,
        _state: &Self::State,
        _hud_ctx: &ExternalDragHudContext<'_>,
    ) -> ExternalDragHudOverride {
        ExternalDragHudOverride::default()
    }

    /// 在本帧首次布局求解完成后触发的只读几何观察与有界收敛钩子。
    ///
    /// 当应用依赖弹性容器的实际布局矩形（如虚拟列表、自适应网格或视口舞台）时，
    /// 可通过 `layout.widget_rect(key)` 读取最新矩形并更新状态；若返回非空 [`DirtyFlags`]，
    /// 运行时将在**同一帧内**最多执行一次二次 `view() + layout()` 收敛，随后再进入绘制提交，
    /// 从而实现窗口最大化、还原、贴靠与面板开关的 0 帧滞后且数学上杜绝布局震荡死循环。
    fn on_after_layout(
        &mut self,
        _state: &mut Self::State,
        _layout: &LayoutQuery<'_>,
        _ctx: &mut AppContext,
    ) -> DirtyFlags {
        DirtyFlags::NONE
    }

    /// 快照应用状态。
    ///
    /// 默认返回 `None`——表示该应用不提供状态快照。框架不关心状态的形状：
    /// 应用想支持「回到探索之前的样子」，就把自己的状态序列化后放进这个
    /// 盒子；不想支持，就让默认实现留着。
    ///
    /// 盒子用 `Arc` 包裹，因此快照可以**反复恢复**——回放与最小复现剪枝
    /// 正是靠这一点：同一个基线要跑上很多遍。
    fn snapshot_state(&self, _state: &Self::State) -> Option<Arc<dyn Any>> {
        None
    }

    /// 恢复应用状态。
    ///
    /// 与 [`Self::snapshot_state`] 配对。默认什么都不做。
    fn restore_state(&mut self, _state: &mut Self::State, _snapshot: &dyn Any) {}

    /// 进程退出前的不可拦截同步清理钩子。
    ///
    /// 无论进程经由 [`WindowCommand::ExitApp`] 还是自然关闭最后一个标准窗口触发退出，
    /// 框架均在销毁渲染资源与 `drop` 运行时之前，按“非主窗先、主窗最后”对全部仍存活窗口
    /// 各触发恰好一次本钩子（幂等防重入）；钩子执行期间新推入的任何 [`WindowCommand`]
    /// 一律排空忽略，防止退出阶段再开窗或触发嵌套关窗。默认空实现。
    fn on_app_exit(&mut self, _state: &mut Self::State, _ctx: &mut AppContext) {}
}

/// 声明式窗口关闭策略：控制原生关闭请求（点击关闭按钮或系统 `CloseRequested`）时的生命周期决策。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowClosePolicy {
    /// 默认策略：先向应用派发 [`AppEvent::CloseRequested`] 保持既有应用兼容，
    /// 并在最后一个窗口关闭时退出进程。
    #[default]
    ExitOnLastWindow,
    /// 隐藏到系统托盘：当存在存活托管托盘且即将关闭最后一个可见窗口时，
    /// 自动隐藏窗口并进入 0 FPS 渲染休眠；若无存活托盘则安全退出，防止僵尸常驻。
    HideToTray,
    /// 自定义策略：始终向应用派发 [`AppEvent::CloseRequested`]，
    /// 由宿主自由决定拦截取消、隐藏到托盘（`SetVisible(false)`）或显式退出（`Close`）。
    Custom,
}

/// 窗口关闭请求在运行器层的纯逻辑决策结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CloseAction {
    /// 直接关闭窗口（若已无存活窗口则退出进程）。
    Exit,
    /// 隐藏窗口到系统托盘并立即进入 0 FPS 渲染休眠。
    HideToTray,
    /// 派发 [`AppEvent::CloseRequested`] 交由应用层自行裁决。
    DispatchToApp,
}

/// 按关闭策略、当前可见窗口数量与托管托盘存活状态计算关闭动作（纯逻辑函数，可供运行器与自定义宿主复用）。
///
/// - [`WindowClosePolicy::HideToTray`]：即将关闭最后一个可见窗口（`visible_window_count <= 1`）时，
///   若存在存活托管托盘则返回 [`CloseAction::HideToTray`]，否则返回 [`CloseAction::Exit`] 防止僵尸常驻；
///   若仍有多个可见窗口则返回 [`CloseAction::DispatchToApp`] 交由宿主关闭当前窗口。
/// - [`WindowClosePolicy::ExitOnLastWindow`] 与 [`WindowClosePolicy::Custom`]：
///   返回 [`CloseAction::DispatchToApp`]，先派发 [`AppEvent::CloseRequested`] 保持向后兼容与宿主完全控制权。
#[must_use]
pub const fn decide_window_close(
    policy: WindowClosePolicy,
    visible_window_count: usize,
    has_live_tray: bool,
) -> CloseAction {
    match policy {
        WindowClosePolicy::HideToTray => {
            if visible_window_count <= 1 {
                if has_live_tray {
                    CloseAction::HideToTray
                } else {
                    CloseAction::Exit
                }
            } else {
                CloseAction::DispatchToApp
            }
        }
        WindowClosePolicy::ExitOnLastWindow | WindowClosePolicy::Custom => {
            CloseAction::DispatchToApp
        }
    }
}

/// 僵尸进程防线判定：当已无任何可见窗口且不存在任何存活托管托盘时返回 `true`，
/// 指示运行器或外部宿主应干净退出进程。
#[must_use]
pub const fn should_exit_windowless(visible_window_count: usize, has_live_tray: bool) -> bool {
    visible_window_count == 0 && !has_live_tray
}

/// 零窗后台常驻纯逻辑状态机：跟踪单窗口可见性与 `HideToTray` 休眠标记，
/// 统一裁决关闭请求、托盘激活唤醒恢复与无托盘防僵尸退出。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowResidencyState {
    pub(crate) visible: bool,
    pub(crate) hidden_to_tray: bool,
}

impl Default for WindowResidencyState {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowResidencyState {
    /// 创建默认处于可见状态的常驻状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            visible: true,
            hidden_to_tray: false,
        }
    }

    /// 返回当前窗口是否处于可见状态。
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.visible
    }

    /// 返回当前是否因 `HideToTray` 策略处于托盘隐藏休眠态。
    #[must_use]
    pub const fn is_hidden_to_tray(&self) -> bool {
        self.hidden_to_tray
    }

    /// 同步窗口可见性（由 `WindowCommand::SetVisible` 或平台 `VisibilityChanged` 驱动）。
    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        if visible {
            self.hidden_to_tray = false;
        }
    }

    /// 显式标记窗口已因 `HideToTray` 隐藏进入 0 FPS 托盘休眠态。
    pub fn mark_hidden_to_tray(&mut self) {
        self.visible = false;
        self.hidden_to_tray = true;
    }

    /// 裁决关闭请求；若命中 [`CloseAction::HideToTray`] 则自动迁移至托盘隐藏休眠态。
    #[must_use]
    pub fn handle_close_request(
        &mut self,
        policy: WindowClosePolicy,
        visible_window_count: usize,
        has_live_tray: bool,
    ) -> CloseAction {
        let action = decide_window_close(policy, visible_window_count, has_live_tray);
        if action == CloseAction::HideToTray {
            self.mark_hidden_to_tray();
        }
        action
    }

    /// 当收到 `TrayEvent::Activated` 时判断是否应自动恢复并聚焦窗口。
    ///
    /// 仅在 [`WindowClosePolicy::HideToTray`] 且当前窗口不可见时返回 `true` 并复位为可见态，
    /// 避免干涉 [`WindowClosePolicy::Custom`] 下宿主自行管理的显隐状态。
    #[must_use]
    pub fn should_restore_on_tray_activate(&mut self, policy: WindowClosePolicy) -> bool {
        if policy == WindowClosePolicy::HideToTray && !self.visible {
            self.visible = true;
            self.hidden_to_tray = false;
            true
        } else {
            false
        }
    }

    /// 单窗口场景下的僵尸进程防线检查：窗口已隐藏且无任何存活托盘时返回 `true`。
    #[must_use]
    pub const fn should_exit_zombie(&self, has_live_tray: bool) -> bool {
        should_exit_windowless(if self.visible { 1 } else { 0 }, has_live_tray)
    }
}

/// 隐藏态窗口延迟复显完成后需执行的原生显窗动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DeferredRevealAction {
    /// 显窗后是否需要同步置顶并激活到前台（`activate_foreground`）。
    pub activate_foreground: bool,
}

/// 窗口从隐藏态复显的延迟显窗状态机。
///
/// 当窗口处于隐藏态并收到复显请求（`WindowCommand::SetVisible(true)` 或 `HideToTray` 托盘自动唤醒）时，
/// 先进入挂起复显态并驱动一帧最新画面完成 `present`，再显式调用 `window.set_visible(true)` 与按需
/// `window.activate_foreground()`，消除先显窗再重绘导致的残留旧帧闪现；若期间收到 `SetVisible(false)`
/// 则取消挂起，若遇最小化、`0x0` 尺寸或帧跳过/失败则走兜底路径立即显窗，防止窗口永久不可见。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DeferredRevealState {
    pub(crate) pending: bool,
    pub(crate) activate_foreground: bool,
    pub(crate) cloak_before_reveal: bool,
    pub(crate) shield_protected: bool,
}

impl DeferredRevealState {
    /// 创建空闲态（无挂起复显）的状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pending: false,
            activate_foreground: false,
            cloak_before_reveal: false,
            shield_protected: false,
        }
    }

    /// 返回当前是否正在等待一帧新画面 `present` 后再显窗或解除 Cloak。
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.pending
    }

    /// 返回当前挂起复显是否处于 `CloakBeforeReveal`（保持 `WS_VISIBLE` + `DWMWA_CLOAK = TRUE`）模式。
    #[must_use]
    pub const fn is_cloak_before_reveal(&self) -> bool {
        self.pending && self.cloak_before_reveal
    }

    /// 返回当前挂起复显是否受内容护盾保护（保护态严禁普通 `fallback_reveal` 放行未重绘脏帧）。
    #[must_use]
    pub const fn is_shield_protected(&self) -> bool {
        self.pending && self.shield_protected
    }

    /// 返回挂起复显完成后是否需要同步激活窗口到前台。
    #[must_use]
    pub const fn wants_activate_foreground(&self) -> bool {
        self.pending && self.activate_foreground
    }

    /// 请求显示窗口：若当前处于隐藏态或已在等待复显，则进入/保持挂起态并返回 `true`；
    /// 若窗口本就可见则返回 `false` 走常规即时路径。
    pub fn request_show(&mut self, currently_visible: bool, activate_foreground: bool) -> bool {
        if !currently_visible || self.pending {
            self.pending = true;
            self.activate_foreground |= activate_foreground;
            true
        } else {
            false
        }
    }

    /// 请求以 `CloakBeforeReveal` 门控显现窗口（允许窗口本就 `WS_VISIBLE` 但处于 `DWMWA_CLOAK = TRUE`）。
    ///
    /// 当 `shield_protected == true` 时，[`Self::fallback_reveal`] 将恒返回 `None`，严禁放行未重绘脏帧；
    /// 仅在干净帧 `present` 或极端兜底提交纯主题色 `ClearColor` 清屏帧后才可消费显现动作。
    pub fn request_cloaked_reveal(
        &mut self,
        activate_foreground: bool,
        shield_protected: bool,
    ) -> bool {
        self.pending = true;
        self.cloak_before_reveal = true;
        self.shield_protected |= shield_protected;
        self.activate_foreground |= activate_foreground;
        true
    }

    /// 在等待复显期间合并 `WindowCommand::ActivateForeground` 意图；
    /// 若当前处于挂起态则记录并在显窗后执行（返回 `true`），否则返回 `false` 立即激活。
    pub fn note_activate_foreground(&mut self) -> bool {
        if self.pending {
            self.activate_foreground = true;
            true
        } else {
            false
        }
    }

    /// 取消挂起复显状态（例如等待期间收到 `SetVisible(false)` 或再次隐藏），返回取消前是否处于挂起态。
    pub fn cancel(&mut self) -> bool {
        let was_pending = self.pending;
        self.pending = false;
        self.activate_foreground = false;
        self.cloak_before_reveal = false;
        self.shield_protected = false;
        was_pending
    }

    /// 新画面成功 `present` 后消费挂起复显状态并返回待执行的显窗/解除 Cloak 动作。
    #[must_use]
    pub fn on_frame_presented(&mut self) -> Option<DeferredRevealAction> {
        if !self.pending {
            return None;
        }
        let action = DeferredRevealAction {
            activate_foreground: self.activate_foreground,
        };
        self.pending = false;
        self.activate_foreground = false;
        self.cloak_before_reveal = false;
        self.shield_protected = false;
        Some(action)
    }

    /// 当帧因最小化、`0x0` 尺寸、节流跳过或渲染/呈现失败而无法正常 `present` 时，
    /// 对普通未受护盾保护窗口立即消费挂起复显状态并返回兜底显窗动作；
    /// 若当前受内容护盾保护（`is_shield_protected()`），则严禁放行未重绘脏帧并直接返回 `None`。
    #[must_use]
    pub fn fallback_reveal(&mut self) -> Option<DeferredRevealAction> {
        if self.shield_protected {
            return None;
        }
        self.on_frame_presented()
    }

    /// 护盾激活态在极端渲染失败/超时并向交换链提交纯主题色 `ClearColor` 清屏帧后，
    /// 消费挂起复显状态并返回待执行的解除 Cloak 动作。
    #[must_use]
    pub fn finish_after_clear_color_fallback(&mut self) -> Option<DeferredRevealAction> {
        self.on_frame_presented()
    }
}

/// 净帧隐藏或净帧最小化完成后的最终目标动作（延续 ADR-0092）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DeferredHideTarget {
    /// 干净帧提交完成后隐藏窗口并休眠（`HideAfterCleanPresent`）。
    #[default]
    Hide,
    /// 干净帧提交完成后最小化窗口（`MinimizeAfterCleanPresent`）。
    Minimize,
}

/// 净帧隐藏（`HideAfterCleanPresent`）默认兜底超时上限（毫秒）。
///
/// 若在此时限内仍未完成干净帧 `present`，宿主将通过兜底路径强制完成隐藏，防止窗口卡在永久可见态。
pub const DEFAULT_DEFERRED_HIDE_TIMEOUT_MS: u64 = 80;

/// 窗口在隐藏或最小化前等待一帧干净画面完成 `present` 的延迟退场状态机
/// （`HideAfterCleanPresent` / `MinimizeAfterCleanPresent`）。
///
/// 当应用关闭模态确认弹窗并请求隐藏窗口（[`WindowCommand::HideAfterCleanPresent`]）或请求净帧最小化
/// （[`WindowCommand::MinimizeAfterCleanPresent`] / `PlatformEvent::MinimizeRequested`）时，
/// 状态机进入挂起态并记录极短兜底截止时间，保持窗口可见并驱动一帧干净画面提交交换链，
/// 待该帧 `present` 完成后再消费目标动作；挂起期间若收到显窗或前台激活请求则立即取消；
/// 若遇最小化、`0x0` 尺寸、帧跳过/呈现失败或超时，则走兜底路径强制完成目标动作，绝不卡死。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DeferredHideState {
    pub(crate) deadline: Option<std::time::Instant>,
    pub(crate) target: DeferredHideTarget,
}

impl DeferredHideState {
    /// 创建空闲态（无挂起净帧隐藏/最小化）的状态机。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            deadline: None,
            target: DeferredHideTarget::Hide,
        }
    }

    /// 返回当前是否正在等待一帧干净画面 `present` 后再隐藏或最小化窗口。
    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.deadline.is_some()
    }

    /// 返回当前挂起的目标退场动作（空闲态为 `None`）。
    #[must_use]
    pub const fn target(&self) -> Option<DeferredHideTarget> {
        if self.deadline.is_some() {
            Some(self.target)
        } else {
            None
        }
    }

    /// 返回当前是否正挂起净帧隐藏（`HideAfterCleanPresent`）。
    #[must_use]
    pub const fn is_pending_hide(&self) -> bool {
        self.deadline.is_some() && matches!(self.target, DeferredHideTarget::Hide)
    }

    /// 返回当前是否正挂起净帧最小化（`MinimizeAfterCleanPresent`）。
    #[must_use]
    pub const fn is_pending_minimize(&self) -> bool {
        self.deadline.is_some() && matches!(self.target, DeferredHideTarget::Minimize)
    }

    /// 返回当前挂起隐藏/最小化的兜底超时截止时间（空闲态为 `None`）。
    #[must_use]
    pub const fn deadline(&self) -> Option<std::time::Instant> {
        self.deadline
    }

    /// 以默认极短超时上限请求净帧隐藏：若窗口当前可见或已在挂起态，则进入/保持挂起态并返回 `true`；
    /// 若窗口本就处于隐藏态则返回 `false`，由调用方直接保持隐藏。
    pub fn request_hide(&mut self, currently_visible: bool, now: std::time::Instant) -> bool {
        self.request_hide_with_timeout(
            currently_visible,
            now,
            std::time::Duration::from_millis(DEFAULT_DEFERRED_HIDE_TIMEOUT_MS),
        )
    }

    /// 以显式超时上限请求净帧隐藏；重复请求不会无限向后推迟既有的兜底截止时间。
    pub fn request_hide_with_timeout(
        &mut self,
        currently_visible: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        self.request_target_with_timeout(DeferredHideTarget::Hide, currently_visible, now, timeout)
    }

    /// 以默认极短超时上限请求净帧最小化（`MinimizeAfterCleanPresent`）。
    pub fn request_minimize(&mut self, currently_visible: bool, now: std::time::Instant) -> bool {
        self.request_minimize_with_timeout(
            currently_visible,
            now,
            std::time::Duration::from_millis(DEFAULT_DEFERRED_MINIMIZE_TIMEOUT_MS),
        )
    }

    /// 以显式超时上限请求净帧最小化；重复请求不会无限向后推迟既有的兜底截止时间。
    pub fn request_minimize_with_timeout(
        &mut self,
        currently_visible: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        self.request_target_with_timeout(
            DeferredHideTarget::Minimize,
            currently_visible,
            now,
            timeout,
        )
    }

    fn request_target_with_timeout(
        &mut self,
        target: DeferredHideTarget,
        currently_visible: bool,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        if !currently_visible && self.deadline.is_none() {
            return false;
        }
        let next_deadline = now + timeout;
        self.deadline = Some(match self.deadline {
            Some(existing) => existing.min(next_deadline),
            None => next_deadline,
        });
        self.target = target;
        true
    }

    /// 取消挂起净帧隐藏/最小化状态（例如等待期间收到 `SetVisible(true)`、前台激活或外部显窗），
    /// 返回取消前是否处于挂起态。
    pub fn cancel(&mut self) -> bool {
        let was_pending = self.deadline.take().is_some();
        self.target = DeferredHideTarget::Hide;
        was_pending
    }

    /// 干净画面成功 `present` 后消费挂起状态并返回目标退场动作。
    #[must_use]
    pub fn on_frame_presented_target(&mut self) -> Option<DeferredHideTarget> {
        let target = self.target;
        let consumed = self.deadline.take().is_some();
        self.target = DeferredHideTarget::Hide;
        consumed.then_some(target)
    }

    /// 干净画面成功 `present` 后消费挂起隐藏/最小化状态；返回 `true` 表示调用方应立即完成退场。
    #[must_use]
    pub fn on_frame_presented(&mut self) -> bool {
        self.on_frame_presented_target().is_some()
    }

    /// 当帧因最小化、`0x0` 尺寸、节流跳过或渲染/呈现失败而无法正常 `present` 时，
    /// 立即消费挂起状态并返回目标退场动作，确保窗口不会卡死。
    #[must_use]
    pub fn fallback_target(&mut self) -> Option<DeferredHideTarget> {
        self.on_frame_presented_target()
    }

    /// 当帧因最小化、`0x0` 尺寸、节流跳过或渲染/呈现失败而无法正常 `present` 时，
    /// 立即消费挂起隐藏/最小化状态并返回 `true`。
    #[must_use]
    pub fn fallback_hide(&mut self) -> bool {
        self.fallback_target().is_some()
    }

    /// 判断当前时刻是否已达到或超过挂起隐藏/最小化的兜底截止时间（不消费状态）。
    #[must_use]
    pub fn is_timed_out(&self, now: std::time::Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }

    /// 轮询兜底超时：若已超时则消费挂起态并返回目标退场动作，否则返回 `None`。
    #[must_use]
    pub fn poll_timeout_target(&mut self, now: std::time::Instant) -> Option<DeferredHideTarget> {
        if self.is_timed_out(now) {
            self.on_frame_presented_target()
        } else {
            None
        }
    }

    /// 轮询兜底超时：若已超时则消费挂起态并返回 `true` 立即执行兜底隐藏/最小化，否则返回 `false`。
    #[must_use]
    pub fn poll_timeout(&mut self, now: std::time::Instant) -> bool {
        self.poll_timeout_target(now).is_some()
    }
}

/// Composite visual content rendered inside the transparent `GhostPurpose::DragProxy` window
/// via standard [`unbound_widgets::UiWidget`] + [`unbound_widgets::TextCtx`] shaping.
#[derive(Clone, Debug)]
pub struct DragProxyContent {
    /// Unified `DragFeedbackHud` specification (primary/secondary copy, tone, key hints, reject reason).
    pub hud_spec: unbound_widgets::DragFeedbackHudSpec,
    /// Optional inline primitive snapshot (automatically rasterized offscreen on the source window
    /// `Renderer` into a [`unbound_gpu::SharedSnapshotTexture`] when routed to a `DragProxy` window).
    pub preview_snapshot: Option<Arc<unbound_widgets::DragSnapshotComposite>>,
    /// 源窗离屏光栅化产出的共享快照纹理（跨窗零拷贝采样，由 `DragProxy` 窗口独立 `Renderer` 绑定本地槽位）。
    pub preview_shared_snapshot: Option<Arc<unbound_gpu::SharedSnapshotTexture>>,
    /// Optional registered external GPU texture slot local to the `DragProxy` window's `Renderer`.
    pub preview_texture_slot: Option<u32>,
    /// Logical size of the preview body in dp (`Vec2::ZERO` renders HUD/badge only).
    pub preview_size: Vec2,
    /// Total selected item count (`>= 2` renders the multi-selection count badge).
    pub total_count: usize,
    /// 预览主体的额外圆角裁剪半径（逻辑 dp；默认为 `0.0`，避免对自带圆角与描边的离屏快照做二次过裁）。
    pub corner_radius: f32,
    /// Preview opacity in `0.0..=1.0`.
    pub opacity: f32,
    /// Optional pre-solved composite layout; when `None`, solved automatically against proxy viewport.
    pub layout: Option<unbound_widgets::DragCompositeLayout>,
}

impl PartialEq for DragProxyContent {
    fn eq(&self, other: &Self) -> bool {
        let shared_eq = match (
            &self.preview_shared_snapshot,
            &other.preview_shared_snapshot,
        ) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.hud_spec == other.hud_spec
            && self.preview_snapshot == other.preview_snapshot
            && shared_eq
            && self.preview_texture_slot == other.preview_texture_slot
            && self.preview_size == other.preview_size
            && self.total_count == other.total_count
            && self.corner_radius == other.corner_radius
            && self.opacity == other.opacity
            && self.layout == other.layout
    }
}

impl DragProxyContent {
    /// Creates a HUD-only payload with no preview body.
    #[must_use]
    pub fn hud_only(hud_spec: unbound_widgets::DragFeedbackHudSpec) -> Self {
        Self {
            hud_spec,
            preview_snapshot: None,
            preview_shared_snapshot: None,
            preview_texture_slot: None,
            preview_size: Vec2::ZERO,
            total_count: 1,
            // 离屏透明快照本身已自带源节点原生圆角与描边，外层 PrimType::Image 默认不做二次圆角裁剪，
            // 避免切掉紧贴外缘的圆角描边；调用方如确需额外圆角裁剪仍可通过 with_corner_radius 显式设置。
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    /// Creates a composite payload backed by an inline [`unbound_widgets::DragSnapshotComposite`].
    #[must_use]
    pub fn with_snapshot(
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
        snapshot: Arc<unbound_widgets::DragSnapshotComposite>,
        total_count: usize,
    ) -> Self {
        let preview_size = snapshot.content_size;
        Self {
            hud_spec,
            preview_snapshot: Some(snapshot),
            preview_shared_snapshot: None,
            preview_texture_slot: None,
            preview_size,
            total_count,
            // 离屏透明快照本身已自带源节点原生圆角与描边，外层 PrimType::Image 默认不做二次圆角裁剪，
            // 避免切掉紧贴外缘的圆角描边；调用方如确需额外圆角裁剪仍可通过 with_corner_radius 显式设置。
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    /// 使用源窗离屏光栅化产出的 [`unbound_gpu::SharedSnapshotTexture`] 构造透明代理窗复合载荷。
    #[must_use]
    pub fn with_shared_snapshot(
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
        snapshot: Arc<unbound_gpu::SharedSnapshotTexture>,
        total_count: usize,
    ) -> Self {
        let logical = snapshot.logical_size();
        let preview_size = Vec2::new(logical[0].max(1.0), logical[1].max(1.0));
        Self {
            hud_spec,
            preview_snapshot: None,
            preview_shared_snapshot: Some(snapshot),
            preview_texture_slot: None,
            preview_size,
            total_count,
            // 离屏透明快照本身已自带源节点原生圆角与描边，外层 PrimType::Image 默认不做二次圆角裁剪，
            // 避免切掉紧贴外缘的圆角描边；调用方如确需额外圆角裁剪仍可通过 with_corner_radius 显式设置。
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    /// Creates a composite payload backed by an external GPU texture bindless slot.
    #[must_use]
    pub fn with_texture_slot(
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
        tex_slot: u32,
        preview_size: Vec2,
        total_count: usize,
    ) -> Self {
        Self {
            hud_spec,
            preview_snapshot: None,
            preview_shared_snapshot: None,
            preview_texture_slot: Some(tex_slot),
            preview_size,
            total_count,
            // 离屏透明快照本身已自带源节点原生圆角与描边，外层 PrimType::Image 默认不做二次圆角裁剪，
            // 避免切掉紧贴外缘的圆角描边；调用方如确需额外圆角裁剪仍可通过 with_corner_radius 显式设置。
            corner_radius: 0.0,
            opacity: 0.94,
            layout: None,
        }
    }

    /// Attaches a pre-solved [`unbound_widgets::DragCompositeLayout`].
    #[must_use]
    pub fn with_layout(mut self, layout: unbound_widgets::DragCompositeLayout) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Sets the total selected item count (`>= 2` displays the count badge).
    #[must_use]
    pub const fn with_total_count(mut self, total_count: usize) -> Self {
        self.total_count = total_count;
        self
    }

    /// Sets the preview corner radius in logical dp.
    #[must_use]
    pub const fn with_corner_radius(mut self, corner_radius: f32) -> Self {
        self.corner_radius = corner_radius;
        self
    }

    /// Sets the preview opacity in `0.0..=1.0`.
    #[must_use]
    pub const fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }
}

/// 标题栏通过冒泡兜底产出的窗口控制意图，由窗口运行器在输入处理后消费执行。
#[derive(Clone, Debug, PartialEq)]
pub enum WindowCommand {
    /// 启动系统原生窗口拖拽。
    StartDrag,
    /// 最小化窗口。
    Minimize,
    /// 切换最大化与还原状态。
    ToggleMaximize,
    /// 请求关闭窗口并经由 [`WindowClosePolicy`] 策略仲裁（标题栏关闭按钮默认走此路径）；
    /// 与 [`Self::Close`] 的区分在于本命令先走策略状态机与 [`AppEvent::CloseRequested`] 协商，
    /// 而 [`Self::Close`] 表示已裁决的强制硬关窗。
    RequestClose,
    /// 已裁决的强制硬关窗命令（跳过 [`WindowClosePolicy`] 策略仲裁，直接关闭当前窗口）。
    Close,
    /// 进程级强制退出命令：无条件跳过所有窗口的 [`WindowClosePolicy`] 与 `HideToTray`，
    /// 按“非主窗先、主窗最后”对全部存活窗口各触发恰好一次 [`Application::on_app_exit`] 后有序退出整个进程。
    ExitApp,
    /// 在指定逻辑坐标处弹出系统原生窗口菜单（Win32 系统菜单，供标题栏空白区右键使用）。
    ShowSystemMenu {
        /// 客户区逻辑像素坐标；`None` 时由平台回落至当前光标位置。
        pos: Option<(f32, f32)>,
    },
    /// 请求平台启动 Win32 OLE 向外文件拖出操作。
    BeginExternalFileDrag(unbound_platform::OutboundFileDragRequest),
    /// 请求平台启动支持多形态载荷与 30ms 反馈探测的原生外拖操作。
    BeginExternalDrag(unbound_platform::OutboundDragRequest),
    /// 同步（创建或重定位）越界无焦点原生弹出窗。
    SyncNativePopup {
        /// 弹出窗逻辑标识（对应浮层节点键）。
        id: u64,
        /// 目标屏幕物理矩形与宿主关联配置。
        config: unbound_platform::PopupWindowConfig,
    },
    /// 显式关闭指定的越界原生弹出窗。
    CloseNativePopup {
        /// 待关闭的弹出窗逻辑标识。
        id: u64,
    },
    /// 更新运行器帧节流与遮挡/最小化暂停策略。
    SetThrottlePolicy(unbound_platform::RenderThrottlePolicy),
    /// 请求多窗口协调器按给定配置打开新窗口。
    OpenWindow(unbound_platform::WindowConfig),
    /// 请求多窗口协调器关闭指定标识的窗口。
    CloseWindow(unbound_platform::WindowId),
    /// 更新原生窗口输入法（IME）候选框锚点区域（客户区物理像素）。
    SetImeCursorArea {
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    /// 设置当前原生窗口可见性。
    SetVisible(bool),
    /// 先保持窗口可见并强制完成一帧无弹窗干净画面 `present`，再隐藏当前原生窗口并休眠。
    HideAfterCleanPresent,
    /// 恢复当前窗口并激活置顶到前台。
    ActivateForeground,
    /// 设置当前原生窗口外框左上角屏幕物理坐标。
    SetOuterPosition { x: i32, y: i32 },
    /// 设置当前原生窗口客户区物理像素尺寸。
    SetInnerSize { width: u32, height: u32 },
    /// 单帧原子设置当前标准窗口外框物理矩形（屏幕物理像素）。
    SetOuterRect(unbound_platform::ScreenRect),
    /// 运行时动态更新当前窗口最小逻辑尺寸（`None` 表示取消最小尺寸限制）。
    SetMinSize(Option<(u32, u32)>),
    /// 运行时动态更新当前窗口最大逻辑尺寸（`None` 表示取消最大尺寸限制）。
    SetMaxSize(Option<(u32, u32)>),
    /// 设置当前原生窗口最大化或还原状态，并可选附带正常态物理外框（Win32 单帧无闪烁落位）。
    SetMaximized {
        /// 目标最大化状态。
        maximized: bool,
        /// 可选正常态物理外框；退出最大化时直接落位至该矩形。
        normal_bounds: Option<unbound_platform::ScreenRect>,
    },
    /// Toggles runtime always-on-top for the current window (standard or floating).
    SetAlwaysOnTop(bool),
    /// 设置当前原生窗口的物理像素裁剪区域；`None` 表示清除裁剪并恢复完整窗口外形。
    SetWindowRegion(Option<WindowRegion>),
    /// 切换当前窗口的系统级真全屏状态（Win32 无边框铺满 `rcMonitor` 并支持退出无损还原）。
    SetFullscreen(bool),
    /// 切换指定窗口的系统级真全屏状态（多窗口协调器定向下发）。
    SetWindowFullscreen {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 目标真全屏状态。
        fullscreen: bool,
    },
    /// 更新当前原生窗口任务栏进度指示器。
    SetTaskbarProgress {
        completed: u64,
        total: u64,
        state: unbound_platform::TaskbarProgressState,
    },
    /// 请求多窗口协调器打开幽灵窗或悬浮浮岛，并可选附带工作区避让/锚定策略。
    OpenFloatingWindow {
        /// 浮窗配置（含角色与初始策略）。
        config: unbound_platform::WindowConfig,
        /// 可选初始定位策略。
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
    },
    /// 请求多窗口协调器打开幽灵窗或悬浮浮岛，并携带请求 `tag` 以便回传真实 `WindowId`。
    OpenFloatingWindowWithTag {
        /// 浮窗配置（含角色与初始策略）。
        config: unbound_platform::WindowConfig,
        /// 可选初始定位策略。
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
        /// 调用方自定义关联标记（原样回传至 `AppEvent::FloatingWindowCreated`）。
        tag: u64,
    },
    /// 运行期热更新指定浮窗的策略（不重建窗口）。
    UpdateFloatingPolicy {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 目标策略。
        policy: unbound_platform::FloatingWindowPolicy,
    },
    /// 以无激活方式显示或隐藏指定浮窗。
    SetWindowVisibleNoActivate {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 目标可见性。
        visible: bool,
    },
    /// 运行期热切换指定浮窗的置顶状态。
    SetWindowAlwaysOnTop {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 是否置顶。
        topmost: bool,
    },
    /// 运行期热切换指定浮窗的鼠标穿透状态。
    SetWindowClickThrough {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 是否启用穿透。
        click_through: bool,
    },
    /// 运行期热更新指定浮窗的屏幕物理外框矩形。
    SetWindowOuterRect {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 目标屏幕物理矩形。
        rect: unbound_platform::ScreenRect,
    },
    /// 将指定浮窗按边缘阈值吸附至当前显示器工作区边界。
    SnapFloatingWindow {
        /// 目标窗口标识。
        id: unbound_platform::WindowId,
        /// 期望屏幕物理矩形。
        desired: unbound_platform::ScreenRect,
        /// 边缘磁吸阈值（物理像素）。
        snap_threshold: i32,
    },
    /// 关闭指定标识的幽灵窗或悬浮浮岛。
    CloseFloatingWindow(unbound_platform::WindowId),
    /// Synchronizes position and visibility of the cross-screen drag proxy ghost window.
    SyncDragProxyGhost {
        /// Visible title for the drag proxy ghost window.
        title: String,
        /// Target outer rectangle in physical screen coordinates.
        screen_rect: unbound_platform::ScreenRect,
        /// Whether the drag proxy ghost window should be visible.
        visible: bool,
    },
    /// Synchronizes position, visibility, and composite render content of the transparent `DragProxy` window.
    SyncDragProxyComposite {
        /// Visible title for the drag proxy ghost window.
        title: String,
        /// Target outer rectangle in physical screen coordinates.
        screen_rect: unbound_platform::ScreenRect,
        /// Whether the drag proxy ghost window should be visible.
        visible: bool,
        /// Composite preview + `DragFeedbackHud` payload rendered via standard `UiWidget` + `TextCtx`.
        content: DragProxyContent,
    },
    /// Closes the cross-screen drag proxy ghost window immediately.
    CloseDragProxyGhost,
    /// Moves a specific target window's outer top-left corner in physical screen coordinates.
    SetTargetOuterPosition {
        /// Target window identifier.
        target: unbound_platform::WindowId,
        /// Target physical X coordinate.
        x: i32,
        /// Target physical Y coordinate.
        y: i32,
    },
    /// Shows or hides a specific target window without stealing focus.
    SetTargetVisible {
        /// Target window identifier.
        target: unbound_platform::WindowId,
        /// Target visibility state.
        visible: bool,
    },
    /// 切换指定目标窗口的保捕获视觉隐身状态（绝不触发 `SW_HIDE` 破坏鼠标捕获）。
    SetTargetVisualStealth {
        /// 目标窗口标识。
        target: unbound_platform::WindowId,
        /// 是否启用保捕获视觉隐身。
        stealth: bool,
    },
    /// 设置指定目标窗口的保捕获视觉不透明度（`0.0..=1.0`，绝不触发 `SW_HIDE` 破坏鼠标捕获）。
    SetTargetVisualOpacity {
        /// 目标窗口标识。
        target: unbound_platform::WindowId,
        /// 目标视觉不透明度（`1.0` 为完全不透明）。
        opacity: f32,
    },
    /// 切换指定目标窗口（含 `Standard` 阶段 1 临时活窗与浮窗）的鼠标穿透状态。
    SetTargetClickThrough {
        /// 目标窗口标识。
        target: unbound_platform::WindowId,
        /// 是否启用指针命中测试鼠标穿透。
        click_through: bool,
    },
    /// Activates a specific target window and brings it to the foreground.
    ActivateTargetWindow {
        /// Target window identifier.
        target: unbound_platform::WindowId,
    },
    /// 先保持窗口可见并完成一帧干净画面 `present`，再最小化当前原生窗口。
    MinimizeAfterCleanPresent,
    /// 先同步启用 `DWMWA_CLOAK = TRUE` 实现零延迟视觉隐身并置位净帧恢复门控，再立即隐藏当前窗口。
    HideAfterImmediateCloak,
    /// 对指定目标窗口（含主窗、副窗与幽灵窗）执行同步 Cloak 零延迟瞬隐并置位净帧恢复门控。
    HideTargetAfterImmediateCloak {
        /// 目标窗口标识。
        target: unbound_platform::WindowId,
    },
    /// 更新当前窗口的自动内容护盾触发策略。
    SetContentShieldPolicy(unbound_platform::WindowContentShieldPolicy),
    /// 切换当前窗口的内容护盾激活态，并可选同步 Iconic 占位缩略图外观规格。
    SetContentShieldActive {
        /// 目标护盾激活态。
        active: bool,
        /// 可选的 Iconic 占位缩略图外观规格。
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    },
    /// 更新当前窗口内容护盾使用的 Iconic 占位缩略图外观规格。
    SetContentShieldIconicSpec(unbound_platform::IconicPlaceholderSpec),
    /// 更新指定目标窗口（含主窗、副窗与幽灵窗）的自动内容护盾触发策略。
    SetTargetContentShieldPolicy {
        /// 目标窗口标识。
        target: unbound_platform::WindowId,
        /// 目标自动护盾策略。
        policy: unbound_platform::WindowContentShieldPolicy,
    },
    /// 切换指定目标窗口（含主窗、副窗与幽灵窗）的内容护盾激活态。
    SetTargetContentShieldActive {
        /// 目标窗口标识。
        target: unbound_platform::WindowId,
        /// 目标护盾激活态。
        active: bool,
        /// 可选的 Iconic 占位缩略图外观规格。
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    },
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct TitleBarBinding {
    pub(crate) minimize_id: u64,
    pub(crate) maximize_id: u64,
    pub(crate) close_id: u64,
    pub(crate) software_drag: bool,
    pub z_order: i32,
    pub seq: u64,
    pub height: f32,
    pub caption_buttons_width: f32,
}

/// 根据标题栏高度、三键动态宽度与阅读方向计算标题栏安全区内边距（ADR-0029）。
#[must_use]
pub(crate) fn compute_title_bar_safe_insets(
    height: f32,
    caption_buttons_width: f32,
    direction: LayoutDirection,
) -> Edges {
    let top = if height.is_finite() && height > 0.0 {
        height
    } else {
        0.0
    };
    let caption_w = if caption_buttons_width.is_finite() && caption_buttons_width > 0.0 {
        caption_buttons_width
    } else {
        0.0
    };
    if top <= 0.0 && caption_w <= 0.0 {
        return Edges::ZERO;
    }
    match direction {
        LayoutDirection::Ltr => Edges::ltrb(0.0, top, caption_w, 0.0),
        LayoutDirection::Rtl => Edges::ltrb(caption_w, top, 0.0, 0.0),
    }
}

/// 事件是否继续沿命中路径向上冒泡。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Propagation {
    /// 事件可继续提供给下一级祖先。
    #[default]
    Bubble,
    /// 处理器已消费事件；运行时停止沿路径向上遍历。
    Stop,
}

/// 归约单个事件的产出结果。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct EventOutcome {
    /// 本次归约导致的失效范围。
    pub dirty: DirtyFlags,
    /// 事件是否仍应继续提供给祖先。
    pub propagation: Propagation,
}

impl EventOutcome {
    /// 产生 `dirty` 变更且继续冒泡的结果。
    #[must_use]
    pub const fn new(dirty: DirtyFlags) -> Self {
        Self {
            dirty,
            propagation: Propagation::Bubble,
        }
    }

    /// 停止事件传播的结果。
    #[must_use]
    pub const fn stopping(dirty: DirtyFlags) -> Self {
        Self {
            dirty,
            propagation: Propagation::Stop,
        }
    }

    /// 将同一结果标记为已消费。
    #[must_use]
    pub const fn stop(self) -> Self {
        Self {
            dirty: self.dirty,
            propagation: Propagation::Stop,
        }
    }
}

/// 冒泡父链的最大深度：异常树的兜底，正常界面远小于此值。
pub(crate) const MAX_BUBBLE_DEPTH: usize = 256;

/// 一次冒泡派发的轨迹采集器。
///
/// 离散指针事件、滚轮与键盘共用同一套「访问路径 / 终止点 / 检查器记录」语义，
/// 避免三处循环各自维护 `visited`、`stopped_at` 与 `record_event` 而逐渐漂移。
pub(crate) struct BubbleTrace {
    pub(crate) kind: &'static str,
    pub(crate) path: Vec<u64>,
    pub(crate) stopped_at: Option<u64>,
    pub(crate) record: bool,
}

impl BubbleTrace {
    pub(crate) fn new(kind: &'static str, record: bool) -> Self {
        Self {
            kind,
            path: Vec::new(),
            stopped_at: None,
            record,
        }
    }

    pub(crate) fn visit(&mut self, node: u64) {
        if self.record {
            self.path.push(node);
        }
    }

    pub(crate) fn stop(&mut self, node: u64) {
        self.stopped_at = Some(node);
    }

    pub(crate) fn finish(self, inspector: &mut Inspector) {
        if self.record {
            inspector.record_event(EventTrace {
                kind: self.kind,
                path: self.path,
                stopped_at: self.stopped_at,
            });
        }
    }
}

/// 单帧中活跃自定义 GPU 视口控件的几何与目标尺寸同步条目。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomViewportFrameEntry {
    /// 自定义 GPU 视口逻辑标识。
    pub viewport_id: unbound_gpu::ViewportId,
    /// 布局求解后的逻辑像素矩形。
    pub logical_rect: Rect,
    /// 经 `effective_scale * render_scale` 派生后的物理像素目标尺寸；退化尺寸时为 `None`。
    pub physical_size: Option<(u32, u32)>,
    /// 本帧生效的渲染分辨率倍率（已钳位）。
    pub render_scale: f32,
    /// 本帧生效的系统与界面综合缩放比（`os_scale * ui_scale`）。
    pub effective_scale: f32,
    /// 可选软件降级外部纹理句柄。
    pub fallback_external_texture: Option<ExternalTextureHandle>,
}

/// 宿主渲染器消费的动态自定义 GPU 视口 Pass 生命周期命令。
#[derive(Clone)]
pub(crate) enum ViewportPassOp {
    /// 动态注册或替换指定视口的自定义 Pass 工厂。
    RegisterFactory {
        id: unbound_gpu::ViewportId,
        factory: std::sync::Arc<dyn Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync>,
    },
    /// 注销指定视口的自定义 Pass 并从设备恢复重放表中移除。
    Unregister { id: unbound_gpu::ViewportId },
}

/// 重建单帧的结果。
/// CPU 侧帧重建快路径分级（ADR-0107）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum CpuRedrawTier {
    /// 无脏标记空操作帧。
    #[default]
    Skipped,
    /// Tier 2：仅内置自驱动画槽位原地直写图元切片（跳过 `app.view()`、Taffy 布局与 `HitRouter`）。
    Tier2DirectPatch,
    /// Tier 1：通用零布局纯重绘（跳过 Taffy 布局；热区未变时跳过 `HitRouter` 重建）。
    Tier1ZeroLayout,
    /// 完整布局/全帧重建路径。
    FullRebuild,
}

/// CPU Tier 2 内置自驱动画槽位的持久化切片元信息（ADR-0107）。
#[derive(Copy, Clone, Debug)]
pub(crate) struct RetainedAnimSlot {
    pub(crate) key: u64,
    pub(crate) rect: Rect,
    pub(crate) control_state: ControlState,
    pub(crate) z_base: u16,
    pub(crate) prim_range: (usize, usize),
    pub(crate) payload_range: (usize, usize),
    pub(crate) clip_idx: u32,
    pub(crate) transform_idx: u32,
    pub(crate) active_opacity: f32,
    pub(crate) z_guard: Option<(u16, unbound_abi::LayerTier)>,
}

#[derive(Clone, Debug)]
pub struct FrameReport {
    /// 渲染器必须上传的差异。
    pub diff: SceneDiff,
    /// 自动推导出的物理像素脏区并集（`None` 表示全帧回退，`Some(EMPTY)` 表示无像素变更）。
    pub damage_rect: Option<unbound_gpu::damage::DamageRect>,
    /// 本帧实际命中的 CPU 重建路径分级。
    pub cpu_redraw_tier: CpuRedrawTier,
    /// 自上一帧以来累积的脏标志。
    pub dirty: DirtyFlags,
    /// 新帧中的图元数量。
    pub primitives: usize,
    /// 本次 diff 需上传的字节数。
    pub bytes: u32,
    /// 某个轻量辅助表（payloads、transforms、clips）是否发生变更，
    /// 需单独重传而无需重新发送整个图元池。
    ///
    pub aux_changed: bool,
    /// 本帧的背景模糊请求。
    pub backdrops: Vec<BackdropRequest>,
    /// 资产中心本帧解码完成的图集矩形。
    ///
    /// 外壳在绘制前通过 [`unbound_gpu::atlas::AtlasSet::upload_batch`] 上传它们；
    /// 运行时本身从不接触 GPU。
    pub atlas_uploads: Vec<AtlasUpload>,
    /// 本帧待窗口运行器执行的外部纹理槽上传、更新与释放操作队列。
    pub external_texture_ops: Vec<ExternalTextureOp>,
    /// 本帧待窗口运行器执行的通用外部纹理（HDR/R32F/Mipmap/Win32/外部视图）GPU 操作队列。
    pub managed_external_texture_ops: Vec<ManagedExternalTextureOp>,
    /// 本帧待窗口运行器或测试驱动执行的视频表面上传、驱逐与释放操作队列。
    pub video_surface_ops: Vec<VideoSurfaceOp>,
    /// 本帧待 GPU 渲染运行器执行的外部纹理/视频表面零拷贝高斯模糊请求列表。
    pub texture_blurs: Vec<TextureBlurRequest>,
    /// 累计派发上传的视频帧总数。
    pub video_frame_upload_count: u64,
    /// 累计因 Latest-Wins 覆盖丢弃的未读视频帧总数。
    pub video_frame_dropped_count: u64,
    /// 当前持有活跃 GPU 纹理槽的视频表面数量。
    pub active_video_surfaces: usize,
    /// 当前所有活跃视频表面合计占用的 VRAM 字节数。
    pub video_vram_bytes: u64,
    /// 累计因超出 VRAM 预算触发的离屏 LRU 驱逐次数。
    pub video_eviction_count: u64,
    /// 当前激活的视频帧上传档位（无头运行时默认为 `VideoUploadTier::HeadlessStub`）。
    pub video_upload_tier: VideoUploadTier,
    /// 本帧活跃的自定义 GPU 视口同步条目列表（不含退化零尺寸视口）。
    pub custom_viewports: Vec<CustomViewportFrameEntry>,
    /// 本帧活跃的自定义 GPU 视口数量。
    pub active_custom_viewports: usize,
    /// 本帧已执行的自定义 GPU 视口渲染通道派发次数。
    pub viewport_pass_dispatches: u32,
    /// 本帧发生物理目标尺寸变更的自定义 GPU 视口次数。
    pub viewport_resize_count: u32,
    /// 当前活跃的 BC7 动态多页图集页数量。
    pub bc7_active_pages: usize,
    /// 当前已驻留 BC7 压缩资产占用的真实显存字节数（1 B/px）。
    pub bc7_vram_bytes: u64,
    /// 本帧按上传节拍出队上传的 BC7 纹理数量。
    pub bc7_uploads_this_frame: usize,
    /// 当前仍在上传队列中等待后续帧排空的 BC7 纹理数量。
    pub bc7_pending_uploads: usize,
    /// 累计因显存预算超限触发的 BC7 离屏 LRU 驱逐次数。
    pub bc7_eviction_count: u64,
    /// 当前是否处于非原生 BC7 透明降级模式。
    pub bc7_fallback_active: bool,
    /// 本帧待窗口运行器执行的 BC7 图集与独立纹理 GPU 操作队列。
    pub bc7_ops: Vec<Bc7GpuOp>,
    /// 本帧待窗口运行器执行的固定格 RGBA8 瓦片图集 GPU 操作队列。
    pub tile_atlas_ops: Vec<TileAtlasOp>,
}

impl FrameReport {
    /// 只读访问本帧活跃的外部 GPU 视口同步条目列表（领域无关通用入口）。
    #[must_use]
    pub fn custom_viewports(&self) -> &[CustomViewportFrameEntry] {
        &self.custom_viewports
    }

    /// 构造空帧报告（当不透明启动画面覆盖屏幕跳过底层 `runtime.frame(0.0)` 时使用）。
    #[must_use]
    pub fn empty() -> Self {
        Self {
            diff: SceneDiff::Identical,
            damage_rect: Some(unbound_gpu::damage::DamageRect::EMPTY),
            cpu_redraw_tier: CpuRedrawTier::Skipped,
            dirty: DirtyFlags::NONE,
            primitives: 0,
            bytes: 0,
            aux_changed: false,
            backdrops: Vec::new(),
            atlas_uploads: Vec::new(),
            external_texture_ops: Vec::new(),
            managed_external_texture_ops: Vec::new(),
            video_surface_ops: Vec::new(),
            texture_blurs: Vec::new(),
            video_frame_upload_count: 0,
            video_frame_dropped_count: 0,
            active_video_surfaces: 0,
            video_vram_bytes: 0,
            video_eviction_count: 0,
            video_upload_tier: VideoUploadTier::HeadlessStub,
            custom_viewports: Vec::new(),
            active_custom_viewports: 0,
            viewport_pass_dispatches: 0,
            viewport_resize_count: 0,
            bc7_active_pages: 0,
            bc7_vram_bytes: 0,
            bc7_uploads_this_frame: 0,
            bc7_pending_uploads: 0,
            bc7_eviction_count: 0,
            bc7_fallback_active: false,
            bc7_ops: Vec::new(),
            tile_atlas_ops: Vec::new(),
        }
    }
}

/// 上下文菜单嵌入式滑块条目的实时轨道几何与规格快照。
#[derive(Clone, Debug)]
pub(crate) struct ActiveContextMenuSliderMeta {
    /// 滑块轨道在视口中的矩形（已计入滚动偏移）。
    pub(crate) track_rect: Rect,
    /// 滑块规格（含 `min`/`max`/`step`/`value`）。
    pub(crate) spec: unbound_widgets::MenuSliderSpec,
}

/// 正在进行指针捕获拖拽的上下文菜单嵌入式滑块会话。
#[derive(Copy, Clone, Debug)]
pub(crate) struct ActiveFlyoutResizeDrag {
    pub(crate) moved: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ActiveContextMenuSliderDrag {
    /// 所属上下文菜单的用户键（`ViewBuilder::context_menu` 有效键）。
    pub(crate) menu_owner_key: u64,
    /// 目标滑块项的完整索引路径。
    pub(crate) path: Vec<usize>,
    /// 捕获开始时冻结的轨道矩形（视口坐标）。
    pub(crate) track_rect: Rect,
    /// 滑块规格（用于指针横坐标到 `[min, max]` 的步进量化映射）。
    pub(crate) spec: unbound_widgets::MenuSliderSpec,
    /// 最近一次派发的步进量化数值（用于拖动去重）。
    pub(crate) last_value: f32,
}

/// 顶部快捷操作按钮的交互与工具提示元数据快照。
pub(crate) struct ActiveContextMenuQuickActionMeta {
    /// 是否启用可交互。
    pub(crate) enabled: bool,
    /// 稳定语义标识。
    pub(crate) id: unbound_widgets::MenuItemId,
    /// 可选悬停工具提示文本。
    pub(crate) tooltip: Option<String>,
    /// 快捷按钮在视口中的锚点矩形（已计入滚动偏移）。
    pub(crate) rect: Rect,
}

/// 单条上下文菜单项的交互元数据快照。
pub(crate) struct ActiveContextMenuItemMeta {
    /// 是否可交互选中。
    pub(crate) selectable: bool,
    /// 是否携带子菜单（含懒加载子菜单）。
    pub(crate) has_submenu: bool,
    /// 激活后是否保持菜单打开。
    pub(crate) keep_open: bool,
    /// 是否声明懒加载且子菜单尚未填充。
    pub(crate) needs_lazy_load: bool,
    /// 稳定语义标识（供懒加载事件派发）。
    pub(crate) id: Option<unbound_widgets::MenuItemId>,
    /// 可选悬停工具提示文本。
    pub(crate) tooltip: Option<String>,
    /// 菜单项在视口中的锚点矩形（已计入滚动偏移）。
    pub(crate) rect: Rect,
    /// 若为嵌入式滑块行，记录其轨道几何与规格快照。
    pub(crate) slider: Option<ActiveContextMenuSliderMeta>,
}

/// 单层已展开上下文菜单面板的布局与交互反解快照。
pub(crate) struct ActiveContextMenuLevel {
    /// 当前层级面板的节点键（根层为 `widget_key`，子菜单层为 `submenu_panel_node`）。
    pub(crate) panel_key: u64,
    /// 从根菜单到达当前层级的父项索引路径（根层为空）。
    pub(crate) path: Vec<usize>,
    /// 当前层级面板在视口中的实际矩形。
    pub(crate) rect: Rect,
    /// 当前层级高亮行索引（用于无焦点环时的键盘方向键回退解析）。
    pub(crate) highlighted: Option<usize>,
    /// 当前层级每项的交互元数据。
    pub(crate) items: Vec<ActiveContextMenuItemMeta>,
}

/// 单帧已挂载上下文菜单（含级联子菜单链）的交互与点击反解条目。
/// 运行时为只读可选文本与提示家族内置的右键菜单保留键。
pub(crate) const BUILTIN_TEXT_CONTEXT_MENU_KEY: u64 = 0x5E1E_C7ED_C097_E470;

/// 运行时托管的内置文本右键上下文菜单打开状态。
#[derive(Clone, Debug)]
pub(crate) struct BuiltinTextContextMenu {
    pub(crate) target_key: u64,
    pub(crate) anchor: Vec2,
    pub(crate) mode: text_copy_fallback::BuiltinTextContextMenuMode,
    /// `CopyOnly` 模式下预解析的待复制原文（`Selectable` 模式恒为 `None`，实时走选区优先）。
    pub(crate) copy_payload: Option<String>,
}

pub(crate) struct ActiveContextMenu {
    /// 调用 `ViewBuilder::context_menu` 时传入的有效键（经 `scoped_key` 作用域混合）。
    pub(crate) owner_key: u64,
    /// 当前上下文菜单会话令牌。
    pub(crate) session_token: unbound_widgets::SessionToken,
    /// 根菜单面板的节点键（用于反解顶部快捷操作按钮热区）。
    pub(crate) root_panel_key: u64,
    /// 本帧已解析的根菜单描述快照（供 Step 2.5 `ContextMenuState::handle_keyboard_session` 驱动）。
    pub(crate) desc: unbound_widgets::MenuDesc,
    /// 顶部快捷操作按钮交互与工具提示元数据列表。
    pub(crate) quick_actions: Vec<ActiveContextMenuQuickActionMeta>,
    /// 当前展开的级联子菜单路径（支持多级嵌套）。
    pub(crate) open_submenu_path: Vec<usize>,
    /// 所有已展开层级的面板快照（索引 0 为根菜单，索引 `d` 为第 `d` 级子菜单）。
    pub(crate) levels: Vec<ActiveContextMenuLevel>,
    /// 若本菜单由运行时自动追加了「Copy Screenshot」保留项，记录其在根菜单中的索引。
    pub(crate) screenshot_item_index: Option<usize>,
    /// 若本菜单由运行时自动追加了「Inspect Element」保留项，记录其在根菜单中的索引。
    pub(crate) inspect_item_index: Option<usize>,
    /// 触发该上下文菜单时的逻辑坐标（点击「Inspect Element」时据此拾取原目标元素）。
    pub(crate) inspect_origin: Vec2,
    /// 当前根菜单是否包含带快捷键悬停弹窗的活跃页脚。
    pub(crate) has_footer_popover: bool,
    /// 当前根菜单页脚快捷键悬停弹窗状态快照（与 `context_menu_hover_popovers` 同步）。
    pub(crate) footer_popover: unbound_widgets::NestedHoverPopoverState,
}

/// 负责事件归约与场景 diff 的应用运行时。
pub(crate) type KeymapOverridesCallback = Box<dyn FnMut(&KeymapOverrides)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AutoScrollMode {
    PendingMiddleDown,
    HoldDrag,
    ClickLocked,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AutoScrollSession {
    pub(crate) scroll_key: u64,
    pub(crate) anchor: Vec2,
    pub(crate) pointer: Vec2,
    pub(crate) axes: unbound_widgets::AutoScrollAxes,
    pub(crate) mode: AutoScrollMode,
    pub(crate) direction: unbound_widgets::AutoScrollDirection,
}

/// 按 [`crate::host_capabilities::HostCapabilities`] 分层构造运行时命令目录。
///
/// - 始终注册 [`unbound_input::BuiltinCommandGroup::WidgetContext`]（全部绑定显式控件语义上下文，无全局常驻热键）；
/// - 仅在 `caps.desktop_commands == true` 时注册 [`unbound_input::BuiltinCommandGroup::DesktopShell`]；
/// - 当 `caps.scale_osd == false` 时确保注销 `VIEW_ZOOM_*` 缩放命令；
/// - `caps.devtools` 独立控制 `DEVTOOLS_TOGGLE` / `DEVTOOLS_PICK_NODE` / `devtools.toggle_dock`：
///   `BareSurface` 下显式开启 `devtools` 时仅绑定 `Ctrl+Shift+I` 与 `Ctrl+Shift+C`（禁用单键 `F12`）；
///   `!caps.devtools` 时注销调试热键确保透传；
/// - `caps.perf_overlay` 独立控制 `PERF_MONITOR_TOGGLE`（`Ctrl+Shift+O`）：
///   开启时注册，关闭时注销确保透传。
pub(crate) fn runtime_command_registry_for_host(
    caps: &crate::host_capabilities::HostCapabilities,
) -> CommandRegistry {
    let mut registry = CommandRegistry::with_builtin_widget_context();
    if caps.desktop_commands {
        registry.register_builtin_desktop_shell();
        if !caps.scale_osd {
            let _ = registry.unregister(&CommandId::new(
                unbound_input::builtin_commands::VIEW_ZOOM_IN,
            ));
            let _ = registry.unregister(&CommandId::new(
                unbound_input::builtin_commands::VIEW_ZOOM_OUT,
            ));
            let _ = registry.unregister(&CommandId::new(
                unbound_input::builtin_commands::VIEW_ZOOM_RESET,
            ));
        }
    }
    if caps.devtools {
        registry.register(
            CommandMeta::new(
                "devtools.toggle_dock",
                "Toggle DevTools Dock Side",
                "Developer",
            )
            .with_source(CommandSource::Builtin)
            .with_keywords(&["devtools", "dock", "right", "bottom"]),
        );
        if caps.is_bare_surface() {
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_TOGGLE,
                    "Toggle DevTools",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "inspector", "debug"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('i')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_PICK_NODE,
                    "Pick Element",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "picker", "inspect", "element"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('c')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
        } else if !caps.desktop_commands {
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_TOGGLE,
                    "Toggle DevTools",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "inspector", "debug"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::function(12),
                ))
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('i')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::DEVTOOLS_PICK_NODE,
                    "Pick Element",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["devtools", "picker", "inspect", "element"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('c')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
        }
    } else {
        let _ = registry.unregister(&CommandId::new(
            unbound_input::builtin_commands::DEVTOOLS_TOGGLE,
        ));
        let _ = registry.unregister(&CommandId::new(
            unbound_input::builtin_commands::DEVTOOLS_PICK_NODE,
        ));
        let _ = registry.unregister(&CommandId::new("devtools.toggle_dock"));
    }
    if caps.perf_overlay {
        if !caps.desktop_commands {
            registry.register(
                CommandMeta::new(
                    unbound_input::builtin_commands::PERF_MONITOR_TOGGLE,
                    "Toggle Performance Monitor",
                    "Developer",
                )
                .with_source(CommandSource::Builtin)
                .with_keywords(&["performance", "fps", "monitor", "hud"])
                .with_default_binding(unbound_input::DefaultBinding::press(
                    unbound_input::InputChord::character('o')
                        .with_ctrl()
                        .with_shift(),
                )),
            );
        }
    } else {
        let _ = registry.unregister(&CommandId::new(
            unbound_input::builtin_commands::PERF_MONITOR_TOGGLE,
        ));
    }
    registry
}

/// 从完整命令目录派生局部输入直通域专用快捷键引擎（剥离全部桌面外壳全局命令组）。
pub(crate) fn build_passthrough_shortcut_engine(
    registry: &CommandRegistry,
    overrides: &KeymapOverrides,
) -> ShortcutEngine<CommandId> {
    registry.build_engine_filtered(overrides, |meta| {
        CommandRegistry::builtin_group_of(meta.id.as_str())
            != Some(unbound_input::BuiltinCommandGroup::DesktopShell)
            && meta.id.as_str() != "devtools.toggle_dock"
    })
}

/// 独立 DevTools 窗口单帧渲染数据包（供 `DevToolsWindowSurface` 提交至独立 Vulkan 交换链）。
#[derive(Clone, Debug, Default)]
pub struct DevToolsUndockedFrame {
    /// 面板产出的 GPU 图元实例列表。
    pub primitives: Vec<GpuPrimitiveInstance>,
    /// 字形与渐变等辅助图元载荷表。
    pub payloads: Vec<GpuPayload>,
    /// 面板树区与详情区硬件裁剪节点表。
    pub clips: Vec<GpuClipNode>,
    /// 本帧新增光栅化字形的图集上传指令。
    pub atlas_uploads: Vec<AtlasUpload>,
    /// 当前帧 VRAM 预览画布零拷贝绑定描述符（若处于预览态）。
    pub vram_preview_binding: Option<unbound_devtools::VramPreviewBinding>,
    /// 预览纹理图元在 `primitives` 中的索引（供独立窗口回填瞬态 `u_atlas_rgba` 槽位）。
    pub vram_preview_primitive_index: Option<usize>,
    /// 面板发射的 64B `GpuInspectorParams` 扩展参数表（供深度重映射与 HDR ToneMap 对称透传）。
    pub inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    /// 双预览槽位逻辑绑定（`[0]` 主槽/左槽，`[1]` 对比副槽/右槽；供 `Frame` 与 `Vram` 共用）。
    pub preview_slots: [Option<unbound_gpu::PreviewSlotBinding>; 2],
    /// 双预览槽位 `PrimType::Image` 图元在 `primitives` 中的索引（供独立窗口回填真实 Bindless 槽位）。
    pub preview_primitive_indices: [Option<usize>; 2],
}

/// 帧内零拷贝模糊图元回填目标：`(primitive_index, blur_source_key, optional_full_uv_p0_p1)`。
pub(crate) type BlurPrimitiveTarget = (
    usize,
    unbound_gpu::TextureBlurSourceKey,
    Option<([f32; 2], [f32; 2])>,
);

/// 进行中的 GPU 异步纹理 Blit 读回状态。
pub(crate) struct ActiveVramReadback {
    pub(crate) job: unbound_gpu::TextureReadbackJob,
    pub(crate) output_path: std::path::PathBuf,
    pub(crate) started_at: std::time::Instant,
}

/// 进行中的后台线程 PNG 编码与写盘任务。
pub(crate) struct ActiveVramEncodeTask {
    pub(crate) started_at: std::time::Instant,
    pub(crate) rx: Receiver<Result<std::path::PathBuf, String>>,
}

/// 原生弹出窗关闭后对同一触发锚点防重开点击的抑制窗口（秒，250ms）。
pub(crate) const NATIVE_POPUP_ANCHOR_SUPPRESS_WINDOW_SEC: f64 = 0.25;

/// 中键自动滚动单帧时间步长安全上限（秒），对标 Firefox `maxTimeDelta = 100ms`。
pub(crate) const AUTO_SCROLL_MAX_DT: f32 = 0.10;

/// 将自动滚动单帧时间步长钳位至 `[0.0, AUTO_SCROLL_MAX_DT]`，非有限值回退为 `0.0`。
pub(crate) fn clamp_auto_scroll_dt(dt: f32) -> f32 {
    if dt.is_finite() {
        dt.clamp(0.0, AUTO_SCROLL_MAX_DT)
    } else {
        0.0
    }
}

/// 原生弹出窗关闭后的锚点短期防重开抑制记录。
#[derive(Copy, Clone, Debug)]
pub(crate) struct NativePopupAnchorSuppress {
    pub(crate) geometry_anchor: Option<u64>,
    pub(crate) lifecycle_anchor: Option<u64>,
    pub(crate) dismissed_at: f64,
}

/// 单窗、多窗与离屏测试宿主对称暴露的帧前渲染上下文（ADR-0133）。
///
/// 统一承载当前窗口 [`AppRuntime`] 与 GPU 渲染器就绪标记，供应用层在帧前钩子中
/// 调度主帧后 ROI GPU Blit 捕获请求，全程严禁暴露裸渲染器或 Vulkan 句柄。
pub struct BeforeRenderContext<'a, A: Application> {
    pub(crate) runtime: &'a mut AppRuntime<A>,
    pub(crate) has_gpu_renderer: bool,
}

impl<'a, A: Application> BeforeRenderContext<'a, A> {
    pub(crate) fn new(runtime: &'a mut AppRuntime<A>, has_gpu_renderer: bool) -> Self {
        Self {
            runtime,
            has_gpu_renderer,
        }
    }

    /// 只读借用当前窗口运行时。
    #[must_use]
    pub fn runtime(&self) -> &AppRuntime<A> {
        self.runtime
    }

    /// 可变借用当前窗口运行时。
    pub fn runtime_mut(&mut self) -> &mut AppRuntime<A> {
        self.runtime
    }

    /// 当前宿主是否已就绪 GPU 渲染器（无头纯逻辑模式或渲染器尚未创建时为 `false`）。
    #[must_use]
    pub const fn has_gpu_renderer(&self) -> bool {
        self.has_gpu_renderer
    }

    /// 向本帧渲染末端排入一次主帧后 ROI GPU Blit 降采样捕获票据。
    ///
    /// 若当前宿主无可用 GPU 渲染器，则直接返回 `false` 不排队。
    pub fn request_post_frame_roi_capture(&mut self, ticket: PostFrameRoiCaptureTicket) -> bool {
        if !self.has_gpu_renderer {
            return false;
        }
        self.runtime.request_post_frame_roi_capture(ticket);
        true
    }

    /// 设置或更新运行时托管实时悬停预览的多目标声明式捕获列表（ADR-0133）。
    pub fn set_active_preview_capture_targets(
        &mut self,
        targets: impl IntoIterator<Item = ActivePreviewCaptureTarget>,
    ) {
        self.runtime.set_active_preview_capture_targets(targets);
    }

    /// 设置或清除运行时托管实时悬停预览的声明式捕获目标（单目标兼容入口，ADR-0133）。
    pub fn set_active_preview_capture_target(
        &mut self,
        target: Option<ActivePreviewCaptureTarget>,
    ) {
        self.runtime.set_active_preview_capture_target(target);
    }
}

/// 统一指针手势吸收状态机。
///
/// 收编控件级强吸收活跃手势（`WidgetReduceOutcome::absorbed()`）以及运行时内置交互
/// （弹层缩放、上下文菜单滑块、滚动条等）的孤儿 `Click` / `DoubleClick` / `DragEnd` 抑制标志，
/// 并通过单一 [`Self::reset`] 生命周期入口确保在取消、失焦与新手势起点彻底清零。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PointerGestureAbsorption {
    /// 当前由自闭环控件强吸收的活跃指针手势 `(owner_key, button)`。
    pub(crate) active_widget: Option<(u64, PointerButton)>,
    /// 控件强吸收手势释放后抑制紧随的 `DragEnd`。
    pub(crate) widget_drag_end: bool,
    /// 控件强吸收手势释放后抑制紧随的 `Click`。
    pub(crate) widget_click: bool,
    /// 控件强吸收手势释放后抑制紧随的 `DoubleClick`。
    pub(crate) widget_double_click: bool,
    /// 抑制紧随弹窗缩放手柄按压/释放后的 `Click` 事件冒泡至卡片或遮罩层。
    pub(crate) popup_resize_click: bool,
    /// 刚完成嵌入式滑块指针释放时抑制紧随其后的合成 `Click`，避免误发 `ContextMenuAction`。
    pub(crate) context_menu_slider_click: bool,
    /// 抑制紧随滚动条按压释放后的孤儿 `Click` 事件，防止误触滚动条下方控件。
    pub(crate) scrollbar_click: bool,
    /// 抑制紧随滚动条按压/释放后的孤儿 `DoubleClick` 事件，防止误触滚动条下方控件。
    pub(crate) scrollbar_double_click: bool,
    /// 抑制紧随已消费菜单/弹层或失配点击后的孤儿 `DoubleClick` 事件。
    pub(crate) next_double_click: bool,
}

impl PointerGestureAbsorption {
    /// 单一生命周期复位入口：彻底清零全部控件强吸收态与点击/双击抑制标志。
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// 新 `PointerDown` 起点按按键语义局部复位：
    /// - 仅当新按键为可接管捕获的主键（`Left` / `Middle`）或与当前 `active_widget` 同键时，
    ///   才清除活跃控件强吸收态与控件级派生抑制标志（避免左键按住强吸收通知期间按下右键/侧键
    ///   抹除左键 `active_widget` 导致后续拖拽与抬起泄漏）；
    /// - 仅在 `PointerButton::Left` 按下时清除左键专属的弹窗缩放/菜单滑块/滚动条/双击抑制标志。
    fn on_pointer_down(&mut self, button: PointerButton) {
        let replaces_active = matches!(button, PointerButton::Left | PointerButton::Middle)
            || self.active_widget.is_some_and(|(_, btn)| btn == button);
        if replaces_active {
            self.active_widget = None;
            self.widget_drag_end = false;
            self.widget_click = false;
            self.widget_double_click = false;
        }
        if button == PointerButton::Left {
            self.popup_resize_click = false;
            self.context_menu_slider_click = false;
            self.scrollbar_click = false;
            self.scrollbar_double_click = false;
            self.next_double_click = false;
        }
    }

    /// 记录控件级强吸收活跃手势起点。
    ///
    /// 若当前已有主键（`Left` / `Middle`）强吸收手势进行中，次键（`Right` / 侧键）不得覆写主键。
    fn begin_widget(&mut self, owner_key: u64, button: PointerButton) {
        let primary_already_active = self.active_widget.is_some_and(|(_, active_btn)| {
            matches!(active_btn, PointerButton::Left | PointerButton::Middle)
        });
        if primary_already_active && !matches!(button, PointerButton::Left | PointerButton::Middle)
        {
            return;
        }
        self.active_widget = Some((owner_key, button));
        self.widget_drag_end = false;
        self.widget_click = false;
        self.widget_double_click = false;
    }

    /// 返回当前是否持有活跃的控件级强吸收手势。
    const fn is_active(&self) -> bool {
        self.active_widget.is_some()
    }

    /// 返回当前活跃强吸收控件的主键（供不携带按钮字段的 `PointerEvent::Drag` 路由）。
    const fn active_widget_owner(&self) -> Option<u64> {
        match self.active_widget {
            Some((owner, _)) => Some(owner),
            None => None,
        }
    }

    /// 若当前活跃强吸收手势匹配指定按键，返回原托管控件主键。
    fn active_widget_for_button(&self, button: PointerButton) -> Option<u64> {
        self.active_widget
            .and_then(|(owner, active_btn)| (active_btn == button).then_some(owner))
    }

    /// 结束控件强吸收手势的 `PointerUp` 阶段：交出原控件主键并武装紧随的
    /// `DragEnd` / `Click` / `DoubleClick` 吸收守卫（避免 `Up` 过早清零导致 `Click` 泄漏）。
    fn finish_widget_up(&mut self, button: PointerButton) -> Option<u64> {
        let (owner, active_btn) = self.active_widget?;
        if active_btn != button {
            return None;
        }
        self.active_widget = None;
        self.widget_drag_end = true;
        self.widget_click = true;
        self.widget_double_click = true;
        Some(owner)
    }

    /// 单次 `pointer_up` 批次（含 `Up` / `DragEnd` / `Click` / `DoubleClick`）派发完毕后收尾清理。
    fn finish_pointer_up_cycle(&mut self, button: PointerButton) {
        if self.active_widget.is_some_and(|(_, btn)| btn == button) {
            self.active_widget = None;
        }
        self.widget_drag_end = false;
        self.widget_click = false;
        self.widget_double_click = false;
    }

    /// 消费控件强吸收手势释放后的 `DragEnd` 抑制标记。
    fn take_widget_drag_end(&mut self) -> bool {
        core::mem::take(&mut self.widget_drag_end)
    }

    /// 消费控件强吸收手势释放后的 `Click` 抑制标记。
    fn take_widget_click(&mut self) -> bool {
        core::mem::take(&mut self.widget_click)
    }

    /// 标记弹窗缩放手柄按压/释放后的 `Click` 抑制。
    fn suppress_popup_resize(&mut self, also_double_click: bool) {
        self.popup_resize_click = true;
        if also_double_click {
            self.next_double_click = true;
        }
    }

    /// 清除弹窗缩放手柄 `Click` 抑制（用于 `Esc` 或弹层卸载定向清理）。
    fn clear_popup_resize(&mut self) {
        self.popup_resize_click = false;
    }

    /// 消费弹窗缩放手柄 `Click` 抑制标记。
    fn take_popup_resize_click(&mut self) -> bool {
        core::mem::take(&mut self.popup_resize_click)
    }

    /// 标记上下文菜单滑块释放后的 `Click` 与 `DoubleClick` 抑制。
    fn suppress_context_menu_slider(&mut self) {
        self.context_menu_slider_click = true;
        self.next_double_click = true;
    }

    /// 清除上下文菜单滑块 `Click` 抑制（用于菜单关闭定向清理）。
    fn clear_context_menu_slider(&mut self) {
        self.context_menu_slider_click = false;
    }

    /// 消费上下文菜单滑块 `Click` 抑制标记，并维持后续 `DoubleClick` 抑制。
    fn take_context_menu_slider_click(&mut self) -> bool {
        if core::mem::take(&mut self.context_menu_slider_click) {
            self.next_double_click = true;
            true
        } else {
            false
        }
    }

    /// 标记滚动条交互后的 `Click` 与 `DoubleClick` 抑制。
    fn suppress_scrollbar(&mut self) {
        self.scrollbar_click = true;
        self.scrollbar_double_click = true;
    }

    /// 查询滚动条 `Click` 抑制标记是否处于激活态。
    const fn is_scrollbar_click_suppressed(&self) -> bool {
        self.scrollbar_click
    }

    /// 在 `DragEnd` 路径中清除滚动条 `Click` 抑制标记。
    fn clear_scrollbar_click(&mut self) {
        self.scrollbar_click = false;
    }

    /// 消费滚动条 `Click` 抑制标记，并维持后续 `DoubleClick` 抑制。
    fn take_scrollbar_click(&mut self) -> bool {
        if core::mem::take(&mut self.scrollbar_click) {
            self.scrollbar_double_click = true;
            true
        } else {
            false
        }
    }

    /// 标记抑制紧随其后的孤儿 `DoubleClick`。
    fn suppress_double_click(&mut self) {
        self.next_double_click = true;
    }

    /// 消费任意来源的 `DoubleClick` 抑制标记（非短路清零全部双击抑制位）。
    fn take_double_click_suppression(&mut self) -> bool {
        let widget = core::mem::take(&mut self.widget_double_click);
        let scrollbar = core::mem::take(&mut self.scrollbar_double_click);
        let next = core::mem::take(&mut self.next_double_click);
        widget || scrollbar || next
    }
}

pub struct AppRuntime<A: Application> {
    pub(crate) app: A,
    pub(crate) state: Box<A::State>,
    pub(crate) ctx: AppContext,
    pub(crate) router: Router,
    pub(crate) focus: FocusManager,
    /// 归约阶段请求聚焦、但目标节点尚未进入当前帧焦点顺序的延迟聚焦请求；在下一帧布局发布新焦点顺序后补发。
    pub(crate) pending_focus_request: Option<(u64, FocusCause)>,
    /// 逐窗隔离的键盘按压激活会话（`Space` 按下 → 同节点松手合成唯一 `Click`）。
    pub(crate) pressed_key_session: Option<keyboard_dispatch::PressedKeySession>,
    /// 上次同步观测到的顶层模态焦点陷阱作用域（用于监测新模态入栈并原子清零按压会话）。
    pub(crate) last_active_modal_scope: Option<ScopeId>,
    /// 布局求解后待执行的嵌套 `BringIntoView` 请求（仅键盘/程序化移焦、ActiveDescendant 或无障碍动作触发）。
    pub(crate) pending_bring_into_view: Option<keyboard_dispatch::BringIntoViewRequest>,
    /// 上一次同步至 `Semantics` 的 `(host, active_descendant)` 快照，用于变更检测与旧宿主清理。
    pub(crate) last_projected_active_descendant: Option<(u64, u64)>,
    /// 当前是否处于 `Enter` 物理按住态（供模态默认动作惯性抑制判定）。
    pub(crate) enter_key_held: bool,
    /// 新模态入栈时若 `Enter` 正处于按住态，则置位直至收到对应的 `Enter` 松手事件。
    pub(crate) enter_key_suppressed_until_release: bool,
    /// 运行时托管的上下文菜单键盘会话状态表（按 `owner_key` 保留高亮、级联路径与 Typeahead 缓冲）。
    pub(crate) context_menu_runtime_states: FxHashMap<u64, unbound_widgets::ContextMenuState>,
    pub(crate) collector: SceneCollector,
    pub(crate) previous_primitives: Vec<GpuPrimitiveInstance>,
    pub(crate) previous_payloads: Vec<GpuPayload>,
    pub(crate) previous_inspector_params: Vec<unbound_gpu::GpuInspectorParams>,
    pub(crate) compare_diff_params: Vec<unbound_gpu::GpuCompareDiffParams>,
    pub(crate) previous_compare_diff_params: Vec<unbound_gpu::GpuCompareDiffParams>,
    pub(crate) previous_transforms: Vec<GpuTransform>,
    pub(crate) previous_clips: Vec<GpuClipNode>,
    pub(crate) diff: SceneDiff,
    pub(crate) dirty: DirtyFlags,
    pub(crate) backdrops: Vec<BackdropRequest>,
    pub(crate) time: f64,
    pub(crate) frame_count: u64,
    /// CPU 侧场景内容修订号：每次实际重建/变更场景时单调递增，供离屏与窗口宿主检测跨帧场景陈旧。
    pub(crate) scene_revision: u64,
    /// 无 GPU 消费方逻辑推进（如 `step_logic_frame` / `settle_runtime`）暂存的待上传图集批次。
    pub(crate) deferred_atlas_uploads: Vec<AtlasUpload>,
    /// 无 GPU 消费方逻辑推进暂存的外部纹理操作队列。
    pub(crate) deferred_external_texture_ops: Vec<ExternalTextureOp>,
    /// 无 GPU 消费方逻辑推进暂存的通用外部纹理操作队列。
    pub(crate) deferred_managed_external_texture_ops: Vec<ManagedExternalTextureOp>,
    /// 无 GPU 消费方逻辑推进暂存的 BC7 图集操作队列。
    pub(crate) deferred_bc7_ops: Vec<Bc7GpuOp>,
    /// 无 GPU 消费方逻辑推进暂存的瓦片图集操作队列。
    pub(crate) deferred_tile_atlas_ops: Vec<TileAtlasOp>,
    /// 运行期动态排队的自定义 3D 视口 Pass 注册与注销队列（由宿主帧同步排空）。
    pub(crate) pending_viewport_pass_ops: Vec<ViewportPassOp>,
    pub(crate) force_rebuild: bool,
    pub(crate) world: UiWorld,
    pub(crate) layout: LayoutEngine,
    pub(crate) text_engine: TextEngine,
    pub(crate) glyph_cache: GlyphCache,
    pub(crate) icon_atlas: unbound_icons::IconAtlas,
    pub(crate) asset_hub: AssetHub,
    /// 可选挂接的进程级跨窗共享托管快照缓存池窗口绑定器（ADR-0133）。
    pub(crate) snapshot_cache_pool: Option<WindowSnapshotPoolBinding>,
    /// 内置托管激活态实时 ROI Blit 捕获调度器（ADR-0133）。
    pub(crate) active_preview_scheduler: ActivePreviewCaptureScheduler,
    /// 当前声明式实时悬停预览捕获目标集合（空集合时零检测零唤醒）。
    pub(crate) active_preview_capture_targets: Vec<ActivePreviewCaptureTarget>,
    /// 标志 `set_active_preview_capture_targets` 之后当帧 `reduce` 又产生了 `DirtyFlags::LAYOUT`
    /// 布局/激活页变更：本帧跳过自动 ROI 捕获并补发一帧 `PAINT`，防止旧目标键原位覆写新页面像素。
    pub(crate) preview_targets_stale_this_frame: bool,
    /// 自定义视口 Pass 调度/尺寸变更单调代次（纳入内容层轻量修订指纹）。
    pub(crate) active_preview_custom_viewport_epoch: u64,
    /// 快照环境主题世代号（主题或表面材质上下文变化时递增）。
    pub(crate) snapshot_theme_generation: u64,
    /// 上一次观测到的窗口逻辑视口分桶（用于自动检测 Resize 并清空回收池）。
    pub(crate) snapshot_last_viewport_bucket: Option<(u32, u32)>,
    /// 上一次观测到的窗口 DPI 分桶（用于自动检测 DPI 变化）。
    pub(crate) snapshot_last_dpi_bucket: Option<u32>,
    /// 上一次观测到的快照池 `purge_epoch`（用于单帧联动清空渲染器回收池）。
    pub(crate) snapshot_pool_last_observed_purge_epoch: u64,
    /// 上一次观测到的快照池有效显存预算（归零时单帧联动清空渲染器回收池）。
    pub(crate) snapshot_pool_last_observed_effective_budget: usize,
    /// 本帧在 `maintain_snapshot_cache_pool_before_present` 中检测到 `purge_all()` 或预算归零时，
    /// 抑制本帧自动 ROI 捕获回灌的标志（在 `prepare_post_frame_roi_capture` 或短路分支中消费清除）。
    pub(crate) snapshot_pool_suppress_auto_capture_this_frame: bool,
    /// 本帧待向渲染器排入的主帧后 ROI Blit 捕获票据。
    pub(crate) pending_post_frame_roi_capture: Option<PostFrameRoiCaptureTicket>,
    /// 未挂接托管快照池时暂存的最近一次主帧后 ROI Blit 捕获产物。
    pub(crate) completed_post_frame_roi_capture: Option<(
        PostFrameRoiCaptureTicket,
        unbound_gpu::PostFrameRoiCaptureResult,
    )>,
    pub(crate) pending: Vec<PendingWidget>,
    pub(crate) mounted_widgets: FxHashMap<u64, (Rect, Arc<dyn ErasedUiWidget>)>,
    /// 本帧活跃可步进控件键索引表（仅收录 `tick(0.0)` 声明保活的控件，ADR-0107）。
    pub(crate) active_tick_widgets: Vec<u64>,
    /// CPU Tier 2 可原地直写的内置自驱动画槽位表（ADR-0107）。
    pub(crate) retained_anim_slots: Vec<RetainedAnimSlot>,
    /// 本帧脏标记是否**仅**来源于内置 Tier 2 动画槽位 tick（用于判定能否跳过 `app.view()`）。
    pub(crate) only_builtin_anim_dirty: bool,
    /// 上一帧 `layout_pending` 是否实际执行了 Taffy 布局求解。
    pub(crate) last_frame_ran_layout: bool,
    /// 最近一帧的浮层栈帧级不变量审计报告（ADR-0126 / #2199）。
    pub(crate) last_overlay_audit: crate::testing::OverlayStackAudit,
    /// 最近一帧自动推导出的物理像素脏区（`None` 表示全帧回退）。
    pub(crate) last_damage_rect: Option<unbound_gpu::damage::DamageRect>,
    /// 最近一帧命中的 CPU 重建快路径分级。
    pub(crate) last_cpu_redraw_tier: CpuRedrawTier,
    /// 累计命中 CPU Tier 1（零布局纯重绘）的帧数。
    pub(crate) tier1_zero_layout_frames: u64,
    /// 累计命中 CPU Tier 2（跳过 `app.view()` 原语直写）的帧数。
    pub(crate) tier2_direct_patch_frames: u64,
    /// 累计因图元数/结构变化从 Tier 2 自动回退至 Tier 1 / 全帧的次数。
    pub(crate) tier2_fallback_count: u64,
    /// 累计跳过 `HitRouter::set_regions` 重建的帧数。
    pub(crate) hit_router_skipped_frames: u64,
    /// 上一次 `advance_with_clock` 是否存在未收敛的内置动画/滚动条淡出/展开过渡。
    pub(crate) last_tick_keep_animating: bool,
    /// 上一次 `tick_with_clock` 派发 `AppEvent::Tick` 是否由应用返回非空脏标记。
    pub(crate) last_tick_app_animating: bool,
    /// 本帧通过 `container_dyn` + `NodeFlags::FOCUSABLE` 注册的可聚焦容器键集合（供 `Enter`/`Space` 键盘激活）。
    pub(crate) focusable_containers: FxHashSet<u64>,
    /// 多部件子热区逻辑矩形表（例如各标签页子项 `tab_item_node`），供 `widget_rect` 精确查询且不污染顶层 `node_keys`。
    pub(crate) sub_widget_rects: FxHashMap<u64, (Rect, u64)>,
    /// 单调递增的布局修订号，用于校验 `sub_widget_rects` 归属当前布局而拒绝过期缓存。
    pub(crate) layout_revision: u64,
    /// 上一次收到 `PointerMove` 悬停通知的已挂载 `UiWidget` 宿主键，用于指针移出时清理子项悬停态。
    pub(crate) last_hovered_widget: Option<u64>,
    /// 节点级精确局部悬停状态机（仅跟踪单次命中节点，避免每帧全表扫描矩形）。
    pub(crate) local_hover: LocalHoverState,
    pub(crate) widget_state: Rc<RefCell<WidgetStateStore>>,
    pub(crate) timers: TimerQueue,
    pub(crate) async_rx: Receiver<AppEvent>,
    pub(crate) scope_shortcut_contexts: FxHashMap<ScopeId, String>,
    /// 本帧注册的指针命中目标上下文映射（`node_key -> PointerTargetContext`）。
    pub(crate) pointer_target_contexts: FxHashMap<u64, PointerTargetContext>,
    /// 鼠标按下时锁定的指针命中目标上下文（用于 `Click` / `Drag` / `Hold` 目标校验与回传）。
    pub(crate) locked_pointer_target: Option<(PointerButton, PointerTargetContext)>,
    /// 已被快捷键引擎在 `PointerDown` / `PointerMove` 阶段消费的鼠标按键（释放时同步阻断透传）。
    pub(crate) shortcut_consumed_pointer_button: Option<PointerButton>,
    /// 当前处于按下状态的鼠标按键（供 `AppEvent::Drag` 对称校验控件按键接收策略）。
    pub(crate) active_pointer_down_button: Option<PointerButton>,
    pub(crate) key_context: Option<String>,
    pub(crate) command_registry: CommandRegistry,
    pub(crate) keymap_overrides: KeymapOverrides,
    pub(crate) shortcut_engine: ShortcutEngine<CommandId>,
    /// 局部输入直通域与裸表面模式下使用的精简快捷键引擎（不含桌面外壳全局命令组）。
    pub(crate) passthrough_shortcut_engine: ShortcutEngine<CommandId>,
    /// 本帧标记为局部输入直通域的节点与作用域键集合。
    pub(crate) input_passthrough_nodes: FxHashSet<u64>,
    /// 本帧标记为局部输入直通域的几何矩形集合（用于无节点命中的裸文本/滚轮判定）。
    pub(crate) input_passthrough_rects: Vec<Rect>,
    pub(crate) shortcut_context_stack: ShortcutContextStack,
    pub(crate) on_keymap_override_changed: Option<KeymapOverridesCallback>,
    pub(crate) last_focused: Option<u64>,
    pub(crate) inspector: Inspector,
    /// DevTools 打开期间持有的控制台订阅守卫（关闭时立即释放，恢复零唤醒空闲）。
    pub(crate) console_subscription: Option<crate::console_capture::ConsoleSubscriptionGuard>,
    /// 上次同步至 DevTools 渲染帧的控制台日志序列号。
    pub(crate) last_observed_console_revision: u64,
    /// UI DevTools 内置启用策略（默认 [`unbound_devtools::DevToolsPolicy::Enabled`]）。
    pub(crate) devtools_policy: unbound_devtools::DevToolsPolicy,
    /// 宿主右键菜单尾部系统组「复制截图」项注入策略（默认 [`ContextMenuScreenshotPolicy::FollowDevTools`]）。
    pub(crate) context_menu_screenshot_policy: ContextMenuScreenshotPolicy,
    /// 最近一次右键按下的逻辑坐标（供上下文菜单「Inspect Element」精准锁定原目标节点）。
    pub(crate) last_right_click_pos: Option<Vec2>,
    /// 宿主通过 [`Self::set_devtools_top_inset`] 显式设置的兼容记录值（顶层视口切分后不再影响布局）。
    pub(crate) devtools_top_inset_override: Option<f32>,
    /// 完整窗口逻辑视口尺寸（停靠 DevTools 顶层视口切分前的原始窗口尺寸）。
    pub(crate) full_viewport: Vec2,
    /// 上一帧应用到宿主应用的顶层视口切分内容矩形（用于检测停靠/尺寸变化触发重排）。
    pub(crate) last_devtools_content_viewport: Rect,
    /// 独立 DevTools 窗口专用输入路由器（隔离独立窗口面板热区）。
    pub(crate) devtools_undocked_router: Router,
    /// 独立 DevTools 窗口专属的焦点管理器与焦点树（与主窗严格隔离）。
    pub(crate) devtools_undocked_focus: FocusManager,
    pub(crate) devtools_undocked_focus_tree: unbound_input::FocusTree,
    /// 独立 DevTools 窗口专属的增量语义树（与主窗语义树严格隔离）。
    pub(crate) devtools_undocked_semantics: unbound_a11y::Semantics,
    /// 独立 DevTools 窗口当前是否处于 IME 预编辑组合态。
    pub(crate) devtools_undocked_ime_preedit_active: bool,
    /// 独立 DevTools 窗口当前 IME 预编辑文本快照。
    pub(crate) devtools_undocked_ime_preedit: String,
    /// 独立 DevTools 窗口当前聚焦节点的逻辑矩形（用于 `set_ime_cursor_area`）。
    pub(crate) devtools_undocked_focused_rect: Option<Rect>,
    /// 停靠态 DevTools 当前聚焦节点的逻辑矩形（用于宿主窗口 `set_ime_cursor_area`）。
    pub(crate) devtools_docked_focused_rect: Option<Rect>,
    /// 轻量 DevTools Step 2.5 浮层键盘会话单槽（独立于宿主 `self.overlays` 与 `UiWorld`）。
    pub(crate) devtools_overlay_session: Option<devtools_input_host::DevToolsOverlaySession>,
    /// 焦点进入 `F9` 独立性能监测器浮层前的宿主焦点归还槽位（按 `Esc` 时归还且不关闭浮层）。
    pub(crate) perf_monitor_return_focus: Option<unbound_input::FocusId>,
    /// 独立 DevTools 窗口最近指针逻辑坐标。
    pub(crate) devtools_undocked_pointer: Vec2,
    /// 独立 DevTools 窗口最近修饰键状态。
    pub(crate) devtools_undocked_modifiers: Modifiers,
    /// 独立 DevTools 窗口最近一次布局或事件视口尺寸（供键盘菜单锚点与滚动换算）。
    pub(crate) devtools_undocked_viewport: Option<Vec2>,
    /// 独立 DevTools 窗口工具栏空白区按下时产生的原生窗口拖拽挂起标志。
    pub(crate) pending_devtools_window_drag: bool,
    /// 独立 DevTools 窗口最近一次目标窗口切换请求（供多窗协调器平滑迁移绑定）。
    pub(crate) devtools_pending_target_switch: Option<u64>,
    /// 停靠模式下本帧发射的 VRAM 预览图元回填目标：`(collector_primitive_idx, binding)`。
    pub(crate) pending_docked_vram_preview: Option<(usize, unbound_devtools::VramPreviewBinding)>,
    /// 停靠模式下本帧发射的双预览槽位回填目标（`[0]` 主槽、`[1]` 副槽）。
    pub(crate) pending_docked_preview_slots: [Option<(usize, unbound_gpu::PreviewSlotBinding)>; 2],
    /// 最近一次在宿主侧成功绑定的双预览槽位 Bindless 槽号（供 `DevToolsSnapshot::frame_preview_slots` 回显）。
    pub(crate) last_bound_frame_preview_slots: [Option<u32>; 2],
    /// 当前选中像素的确定性 Pixel History 缓存（按 `(capture_id, [px, py])` 键入）。
    pub(crate) frame_pixel_history_cache:
        Option<(u64, [u32; 2], Vec<unbound_gpu::PixelHistoryEntry>)>,
    /// 待在下一 GPU 帧执行的 Pixel History 查询请求 `(capture_id, [px, py])`。
    pub(crate) pending_frame_pixel_history: Option<(u64, [u32; 2])>,
    /// 待在下一 GPU 帧执行的 Frame 面板当前纹理 PNG 私有目录导出请求。
    pub(crate) pending_frame_export: bool,
    /// 待处理的两帧隔离异步区域截图槽位。
    pub(crate) pending_clipboard_screenshot: Option<PendingClipboardScreenshot>,
    /// 最近一次区域截图的结果状态（成功时为物理像素 `(width, height)`）。
    pub(crate) last_clipboard_screenshot_feedback:
        Option<Result<(u32, u32), ClipboardScreenshotError>>,
    /// `Frame` 面板画布最近一次左键点击时间戳（毫秒，用于双击重置 Fit）。
    pub(crate) frame_last_canvas_click_ms: Option<u64>,
    /// 待提交给 GPU 的 VRAM PNG 导出请求资源 ID。
    pub(crate) pending_vram_export: Option<u64>,
    /// 进行中的 GPU 异步 Blit 纹理读回任务。
    pub(crate) active_vram_readback: Option<ActiveVramReadback>,
    /// 进行中的后台线程 PNG 编码与落盘接收端。
    pub(crate) active_vram_encode_rx: Option<ActiveVramEncodeTask>,
    /// 可配置 VRAM PNG 导出目录（默认回退系统临时目录）。
    pub(crate) vram_export_dir: Option<std::path::PathBuf>,
    /// VRAM 预览画布拖拽平移的上一指针坐标（支持左键与中键）。
    pub(crate) vram_pan_last_pos: Option<Vec2>,
    /// VRAM 预览画布当前正在拖拽平移的鼠标按键（`Left` 或 `Middle`）。
    pub(crate) vram_pan_button: Option<PointerButton>,
    /// VRAM 预览画布最近一次左键点击时间戳（毫秒，用于双击重置 Fit）。
    pub(crate) vram_last_canvas_click_ms: Option<u64>,
    /// VRAM 资源树表最近一次行点击 `(row_idx, timestamp_ms)`（用于 350ms 双击折展）。
    pub(crate) vram_last_row_click: Option<(usize, u64)>,
    pub(crate) performance: PerformanceCollector,
    /// 每窗独占写的渲染捕获仓库（完全独立于 `PerformanceCollector` 与 `TelemetryMode::Off`）。
    pub(crate) render_captures: RenderCaptureStore,
    /// 由控制面 `render_set_diagnostic_mode` 显式激活的主视口实时诊断模式覆盖（`None` 时回退 F12 面板状态）。
    pub(crate) mcp_live_diagnostic_mode: Option<unbound_gpu::DiagnosticViewMode>,
    /// 本帧冻结的纯宿主图元数量（不含 F9 浮层、DevTools 高亮/面板等诊断覆盖层）。
    pub(crate) host_primitive_count: usize,
    /// 本帧冻结的纯宿主毛玻璃后景数量（不含 F9 浮层与 DevTools 叠层）。
    pub(crate) host_backdrop_count: usize,
    /// 本帧冻结的纯宿主字形实例数量（不含诊断覆盖层）。
    pub(crate) host_glyph_count: u32,
    /// 本帧已应用到宿主图元坐标的停靠偏移量（左侧停靠时非零，供单帧解剖归约回宿主内容坐标系）。
    pub(crate) last_host_offset: Vec2,
    /// 最近一帧测量的 CPU 分阶段耗时（`tick_ms` / `view_ms` / `layout_ms` / `upload_ms`）。
    pub(crate) last_frame_cpu_timing: CpuStageTiming,
    /// 宿主可选注入的堆分配器统计提供者。
    pub(crate) allocator_stats_provider: Option<Arc<dyn AllocatorStatsProvider>>,
    pub(crate) debug_sanitizers: bool,
    /// 根背景清屏 alpha：0 让 DWM 后景材质透出，1 输出主题表面色。
    ///
    /// 宿主在每帧回调里按后景计划写入，窗口运行器在渲染前应用。它只影响清屏色，
    /// 不改变交换链配置，因此可以在运行期自由切换。
    pub(crate) clear_alpha: f32,
    /// 窗口外观意图（默认关闭）。
    pub(crate) backdrop_intent: AppearanceIntent,
    pub(crate) backdrop_strength: f32,
    /// 当前交换链是否真的按预乘 alpha 创建（原生后景的前提）。
    ///
    /// 宿主据此决定后景来源：驱动或表面不支持时交换链会回退为不透明，此时
    /// 请求原生材质只会得到「内容盖住材质」的结果，必须继续走自绘。
    pub(crate) premultiplied_surface: bool,
    pub(crate) node_keys: FxHashMap<u64, NodeId>,
    /// 最近一帧 `UiCanvas` 上报的连续文本 Arena 快照（保留容量，供右键复制回退命中）。
    pub(crate) last_frame_text_arena: text_copy_fallback::FrameTextArena,
    /// 命中区域键 → 所属控件节点键，由 `SceneCollector` 每帧登记。
    pub(crate) hit_owners: FxHashMap<u64, u64>,
    pub(crate) overlay_hit_owners: FxHashMap<u64, u64>,
    pub(crate) seen_keys: FxHashSet<u64>,
    /// 复用暂存缓冲：收集本帧消失的旧节点键值，避免每帧堆分配临时 `Vec`。
    pub(crate) vanished_nodes_scratch: Vec<(u64, NodeId)>,
    pub(crate) declared_children: FxHashMap<NodeId, Vec<NodeId>>,
    pub(crate) ephemeral_nodes: Vec<NodeId>,
    pub(crate) memo_cache: ViewMemoCache,
    pub(crate) last_layout_stats: LayoutStats,
    pub(crate) layout_initialized: bool,
    pub(crate) overlays: OverlayManager,
    pub(crate) window_content_overlay: WindowContentOverlayState,
    pub(crate) scroll_areas: Vec<unbound_widgets::ScrollableArea>,
    pub(crate) logical_viewports: Vec<LogicalViewportArea>,
    pub(crate) managed_scroll_area_persistence: FxHashMap<u64, unbound_widgets::ScrollPersistence>,
    pub(crate) active_settings_expanders: Rc<RefCell<Vec<u64>>>,
    pub(crate) active_panel_stacks: Rc<RefCell<Vec<u64>>>,
    pub(crate) animation_demand: Rc<RefCell<AnimationDemandTracker>>,
    pub(crate) active_content_animations: Rc<RefCell<ActiveContentAnimations>>,
    /// 运行时 FLIP 集合布局过渡与只读 Ghost 退场管理器。
    pub(crate) layout_transitions: crate::layout_transition::LayoutTransitionRuntime,
    pub(crate) overlay_motion: crate::overlay_motion::OverlayMotionRuntime,
    /// 窗口级稀疏托管图标微动效控制器（Spec `#1918` / `#1922`）。
    pub(crate) icon_motions: crate::icon_motion::IconMotionController,
    /// 窗口级统一骨架扫光相位 `[0.0, 1.0)`。
    pub(crate) shimmer_phase: f32,
    /// 窗口级统一加载环旋转相位 `[0.0, 1.0)`。
    pub(crate) spinner_phase: f32,
    pub(crate) scroll_persistence: ScrollPersistenceManager,
    /// 共享弹窗拖拽缩放会话引擎（ADR-0118：Preview/Commit 隔离、光标锁定与原生弹出窗切换抑制）。
    pub(crate) popup_resize_session: PopupResizeSession,
    /// 本帧声明的可缩放标准模态框元数据表（每帧重建前清空）。
    pub(crate) pending_resizable_modals: Vec<dialogs::PendingResizableModal>,
    pub(crate) registered_resizable_modals: Vec<dialogs::RegisteredResizableModal>,
    /// 当前是否由 `AppRuntime` 指针命中标准模态框手柄启动的缩放拖拽（避免劫持外部直接驱动的 `PopupResizeSession`）。
    pub(crate) active_modal_resize_drag: bool,
    /// 本次弹窗缩放拖拽是否已实际发生指针位移（区分纯点击与真实拖拽提交）。
    pub(crate) popup_resize_drag_moved: bool,
    /// 统一指针手势吸收状态机（控件强吸收与内置交互点击/双击抑制）。
    pub(crate) pointer_gesture_absorption: PointerGestureAbsorption,
    pub(crate) auto_scroll: Option<AutoScrollSession>,
    pub(crate) auto_scroll_disabled: FxHashSet<u64>,
    pub(crate) edge_autoscroll: Option<EdgeAutoScrollLease>,
    pub(crate) drag_arbitrator: DragSessionArbitrator,
    /// 窗口级框架防误触拖拽守卫状态机（与 `drag_arbitrator` 同步原子取消）。
    pub(crate) drag_guard: unbound_workspace::DragGuardSession,
    /// 窗口级单一事实源全局拖拽状态（统一汇流 OS 外拖、异步探盘回填与进程内数据拖拽）。
    pub(crate) global_drag_state: GlobalDragState,
    pub(crate) suppress_pointer_up_button: Option<PointerButton>,
    /// 当前窗口是否正处于原生外拖（`DoDragDrop`）模态接管期间；期间禁止失焦或 `CaptureLost` 误发 `PointerCancel`。
    pub(crate) outbound_drag_active: bool,
    /// 当前窗口是否正处于外部系统文件/载荷拖拽悬停态（用于修饰键变更时实时重算拖放协商与 HUD）。
    pub(crate) external_drag_hover_active: bool,
    /// 外部拖拽后台限时异步 `symlink_metadata` 探测调度器（按单调 `generation_id` 限流）。
    pub(crate) external_drag_probe: external_drag_probe::ExternalDragProbeCoordinator,
    /// 最近一次已在 `poll_async` 中标记刷新的外部拖拽探测完成世代号（避免重复置脏）。
    pub(crate) last_seen_external_drag_probe_gen: u64,
    /// 是否默认启用框架自动托管的外部拖入毛玻璃 HUD（默认 `true`）。
    pub(crate) managed_external_drag_hud_enabled: bool,
    /// 当前活跃的外部拖入托管 HUD 会话状态（悬停时生效，离开或投放后清空）。
    pub(crate) managed_external_drag_hud: Option<external_drag_probe::ManagedExternalDragHudState>,
    /// 当前托管外部拖拽 HUD 所处的双轨载体（窗内内联浮层 vs 跨窗 `GhostPurpose::DragProxy`）。
    pub(crate) active_managed_external_drag_hud_carrier: Option<DragHudCarrier>,
    /// 当前窗口作为 `GhostPurpose::DragProxy` 透明代理窗时的内置复合渲染载荷。
    pub(crate) drag_proxy_content: Option<DragProxyContent>,
    /// 本次左键按下是否已被运行时滚动条交互（滑块拖拽或轨道翻页/跳转）接管。
    pub(crate) scrollbar_press_consumed: bool,
    pub(crate) last_pointer_down_stopped: bool,
    /// 最近一次 `PointerDown` 触发 `Propagation::Stop`（含内置控件消费）的节点键。
    pub(crate) last_pointer_down_stopped_node: Option<u64>,
    /// 最近一次 `Click` 触发 `Propagation::Stop`（含内置控件消费）的节点键。
    pub(crate) last_click_consumed_target: Option<u64>,
    pub(crate) last_pointer_down_target: Option<u64>,
    /// 当前正在拖拽的分割面板控件键（在 `PointerDown` 命中分隔条或子热区时建立，避免 `Drag` 不冒泡导致丢失）。
    pub(crate) active_split_drag: Option<u64>,
    pub(crate) suppress_context_menu_on_up: bool,
    /// 按下那刻展开的冒泡路径，供释放时校验目标一致性（路径不再随帧间树变化漂移）。
    pub(crate) last_pointer_down_path: Vec<u64>,
    /// 本帧注册的标题栏根容器及其控制按钮映射。
    pub(crate) title_bar_bindings: FxHashMap<u64, TitleBarBinding>,
    /// 本帧标题栏绑定的单调递增登记序号（用于同 Z 序下确定性选取后登记者）。
    pub(crate) title_bar_binding_seq: u64,
    /// 本帧注册的标题栏非空紧缩插槽吸收热区键集合（用于阻止插槽间隙误触拖拽/系统菜单）。
    pub(crate) title_bar_slot_shields: FxHashSet<u64>,
    /// 冒泡终点兜底产出的待执行窗口命令队列。
    pub(crate) window_commands: Vec<WindowCommand>,
    /// 进程退出前同步清理钩子 [`Application::on_app_exit`] 是否已触发（幂等防重入）。
    pub(crate) app_exit_invoked: bool,
    /// 上一帧生效的总缩放比（`os_scale * ui_scale`），用于检测 `reduce` 内缩放变更并同帧重排。
    pub(crate) last_effective_scale: f32,
    /// 已同步到文本引擎的东亚字体族（涵盖用户显式覆写与界面语言默认项）。
    pub(crate) applied_cjk_family: Option<String>,
    /// 已同步到文本引擎的全局界面字体族覆盖。
    pub(crate) applied_ui_font_family: Option<String>,
    /// 已同步到文本引擎的全局等宽字体族覆盖。
    pub(crate) applied_mono_font_family: Option<String>,
    /// 已同步到文本渲染路径的全局文字缩放因子。
    pub(crate) applied_font_scale: f32,
    pub(crate) applied_surface_context: unbound_widgets::SurfaceContext,
    /// 本帧声明的语义标注：控件键 → 标注意图。
    ///
    /// 复用同一张表，避免每帧重新分配；语义标注的规模通常远小于控件数量。
    pub(crate) semantic_intents: FxHashMap<u64, SemanticIntent>,
    pub(crate) semantic_regions: Vec<(Option<NodeId>, SemanticRegion)>,
    /// 表单控件双向绑定集合。
    pub(crate) form_bindings: FormBindingStore,
    /// 本帧通过 `bind_action` / `button_action` / `icon_button_action` 登记了强类型动作的节点键集合。
    pub(crate) bound_action_keys: FxHashSet<u64>,
    /// 最近一帧登记在 `bound_action_keys` 中但未产出任何 `HitRegion` 的键（升序去重，供诊断与测试断言）。
    pub(crate) unhit_bound_action_keys: Vec<u64>,
    pub(crate) registered_selects: Vec<(u64, unbound_widgets::SelectDesc)>,
    pub(crate) active_select_popups: Vec<ActiveSelectPopup>,
    /// 挂起待下帧校验的下拉选择提交（用于检测受控 `Select` 静默回弹）。
    pub(crate) pending_select_commits: FxHashMap<u64, PendingSelectCommit>,
    /// 受控 `Select` 提交后在下一帧被旧 `initial_selection` 回弹覆盖的累计诊断次数。
    pub(crate) select_controlled_rollback_count: u64,
    /// 最近一次完成左键点击的节点键（用于展开下拉弹窗内跨目标选项点击放行左键冷却）。
    pub(crate) last_left_click_target: Option<u64>,
    pub(crate) active_address_bars: Vec<ActiveAddressBarOverlay>,
    /// 已向 `OverlayManager` 登记的地址栏内置浮层键集合（每帧差集清理陈旧条目）。
    pub(crate) registered_address_bar_overlays: FxHashSet<u64>,
    /// 当前帧 `layout_pending` 期间收集的地址栏内置浮层键暂存集合。
    pub(crate) frame_address_bar_overlays: FxHashSet<u64>,
    pub(crate) active_search_boxes: Vec<ActiveSearchBoxOverlay>,
    pub(crate) address_bar_hover_popovers: FxHashMap<u64, unbound_widgets::NestedHoverPopoverState>,
    pub(crate) search_box_hover_popovers: FxHashMap<u64, unbound_widgets::NestedHoverPopoverState>,
    /// 上下文菜单根面板页脚快捷键悬停弹窗状态（按 `owner_key` 索引）。
    pub(crate) context_menu_hover_popovers:
        FxHashMap<u64, unbound_widgets::NestedHoverPopoverState>,
    /// 上下文菜单根面板最近一次同步的会话令牌（用于同键替换会话时重置旧悬停弹窗）。
    pub(crate) context_menu_hover_sessions: FxHashMap<u64, unbound_widgets::SessionToken>,
    /// 本帧内已关闭但尚未触发下一帧重建的 `Select` 弹层容器键集合，防止浮层查询返回陈旧状态。
    pub(crate) dismissed_select_popups: FxHashSet<u64>,
    /// 本帧已挂载的上下文菜单项与级联子菜单面板表，用于悬停展开与点击反解。
    pub(crate) active_context_menus: Vec<ActiveContextMenu>,
    /// 运行时为 `SelectableTextDesc` 及 5 类提示组件内置的右键复制/全选上下文菜单状态。
    pub(crate) builtin_text_context_menu: Option<BuiltinTextContextMenu>,
    /// 本帧由上下文菜单托管工具提示管线挂载的 `OverlayKind::Tooltip` 浮层键。
    pub(crate) active_context_menu_tooltip_overlay: Option<u64>,
    /// 跨帧持久化的上下文菜单级联子菜单展开路径（按 `owner_key` 索引）。
    pub(crate) context_menu_submenu_paths: FxHashMap<u64, Vec<usize>>,
    /// 当前正在拖拽的上下文菜单嵌入式滑块捕获会话（拖拽期间阻止外点关闭）。
    pub(crate) active_context_menu_slider_drag: Option<ActiveContextMenuSliderDrag>,
    pub(crate) context_menu_lazy_dispatched: FxHashMap<
        u64,
        (
            unbound_widgets::SessionToken,
            FxHashSet<unbound_widgets::MenuItemId>,
        ),
    >,
    /// 主窗口客户区左上角在屏幕物理坐标系中的位置，用于换算越界原生弹出窗矩形。
    pub(crate) window_screen_origin: (i32, i32),
    /// 最近一次已派发的窗口外框位置，用于对高频移动事件去重。
    pub(crate) last_moved_pos: Option<(i32, i32)>,
    /// 归属的平台窗口标识（用于构造 `PopupWindowConfig::owner`）。
    pub(crate) window_owner_id: unbound_platform::WindowId,
    /// 当前已同步至原生弹出窗宿主的越界浮层集合：`overlay_key -> config`。
    pub(crate) active_native_popups: FxHashMap<u64, unbound_platform::PopupWindowConfig>,
    pub(crate) exploded_view: crate::exploded_view::ExplodedViewState,
    pub(crate) exploded_raw_prim_tags: Vec<crate::exploded_view::RawLayerTag>,
    pub(crate) exploded_raw_canvas_tags: Vec<crate::exploded_view::RawLayerTag>,
    pub(crate) exploded_raw_region_tags: Vec<crate::exploded_view::RawLayerTag>,
    pub(crate) exploded_last_tree_click: Option<(u64, u64)>,
    /// 真正脱离主窗口 GPU 管线、由独立 OS 原生子窗独立绘制的浮层节点键集合。
    ///
    /// 与仅表示意图声明的 `FlyoutDesc::prefer_native_popup` 严格区分：仅当宿主确认浮层进入独立原生子窗渲染时
    /// 才记入此集合并触发 `Translucent` 降级，避免主窗内联绘制的浮层被误剥离应用内亚克力模糊（ADR-0069）。
    pub(crate) detached_native_popup_overlays: FxHashSet<u64>,
    /// 本帧归属于 `OverlayKind::Tooltip` 浮层的 `pending` 索引集合（发射后强制剥离命中区与焦点）。
    pub(crate) tooltip_pending_indices: FxHashSet<usize>,
    /// 视口级防震荡避让会话（封装四级避让求解内核、非对称滞回与跨层排除区）。
    pub(crate) avoidance_session: crate::avoidance_session::AvoidanceSession,
    /// 本帧通过 `ViewBuilder` 声明的帧级排除区列表（在 Taffy 布局后实时解析并无条件刷新）。
    pub(crate) pending_frame_exclusion_zones: Vec<crate::flyout::FrameExclusionZoneDecl>,
    /// 距离上一次避让动画求解累积的真实时间步长（秒）。
    pub(crate) pending_avoidance_dt_sec: f32,
    /// 最近一帧避让矩形动画是否仍在收敛中（用于驱动重绘与 `next_wake_in` 唤醒）。
    pub(crate) has_active_avoidance_animations: bool,
    /// 窗口连续缩放结束后的自动静默解锁时间戳（毫秒；到期后自动调用 `set_resizing(false)`）。
    pub(crate) resize_settle_deadline_ms: Option<u64>,
    /// 原生弹出窗关闭后针对原锚点的短期防重开抑制记录（窗口 ~250ms）。
    pub(crate) native_popup_dismiss_suppress: Option<NativePopupAnchorSuppress>,
    /// 本帧待单帧自适应落位与非重叠合批的 Flyout 列表。
    pub(crate) pending_flyout_placements: Vec<crate::flyout::PendingFlyoutPlacement>,
    /// 本帧存活的声明式浮层根节点列表（供 `LayerAllocator` 统一分配并回填 `PackedZ`）。
    pub(crate) pending_declarative_overlay_nodes: Vec<(u64, NodeId)>,
    pub(crate) active_resizable_flyouts: Vec<crate::flyout::ActiveResizableFlyout>,
    pub(crate) active_flyout_resize_drag: Option<ActiveFlyoutResizeDrag>,
    /// 本帧新打开且启用 `auto_focus_on_open` 的 Flyout 焦点作用域列表（在 `reconcile_focus_tree` 中入焦）。
    pub(crate) pending_flyout_auto_focus_scopes: Vec<(u64, ScopeId)>,
    /// 本帧因可用空间不足触发局部子树重排的 Flyout 确定性计数器（快路径为 0，单压缩为 1）。
    pub(crate) flyout_subtree_relayout_count: usize,
    /// 本帧最终提交至 GPU 的唯一 split_z 分段数（供非重叠同级合批确定性门禁断言）。
    pub(crate) last_frame_split_z_tiers: usize,
    /// 本帧由 LayerAllocator 裁决出的节点级共享 BackdropRequest split_z（不篡改 packed_z）。
    pub(crate) pending_backdrop_split_z: FxHashMap<u64, u16>,
    /// 运行时全局唯一的托管工具提示状态机（ADR-0035）。
    pub(crate) managed_tooltip: ManagedTooltipState,
    /// 应用层在指针事件归约中显式覆写的光标形态（跨重绘帧保活，避免帧末 `sync_router_context` 冲刷导致闪烁）。
    pub(crate) app_cursor_override: Option<CursorKind>,
    /// 已提交的自定义 GPU 视口 Bindless 纹理槽位表。
    pub(crate) custom_viewport_slots: FxHashMap<unbound_gpu::ViewportId, u32>,
    /// 上一次观测到的自定义 GPU 视口物理像素尺寸表（用于统计 resize 次数）。
    pub(crate) custom_viewport_last_physical: FxHashMap<unbound_gpu::ViewportId, (u32, u32)>,
    /// 最近一帧活跃的自定义 GPU 视口同步条目快照。
    pub(crate) custom_viewport_last_entries: Vec<CustomViewportFrameEntry>,
    pub(crate) last_texture_blurs: Vec<TextureBlurRequest>,
    pub(crate) last_blur_primitive_targets: Vec<BlurPrimitiveTarget>,
    /// 窗口运行器上报的待结算自定义 GPU 视口通道派发次数。
    pub(crate) custom_viewport_pending_dispatches: u32,
    /// 运行时动态覆写的自定义 GPU 视口渲染倍率表（不触发布局脏标志）。
    pub(crate) custom_viewport_render_scale_overrides: FxHashMap<unbound_gpu::ViewportId, f32>,
    /// 是否有自定义 GPU 视口渲染倍率覆写待在下一帧快路径同步。
    pub(crate) custom_viewport_scale_dirty: bool,
    /// 本帧累计的自定义 GPU 视口物理目标尺寸变更次数。
    pub(crate) custom_viewport_frame_resize_count: u32,
    /// 最近一次观测到的键盘修饰键状态。
    pub(crate) current_modifiers: Modifiers,
    /// 与 `AppContext` 共享的托管系统托盘宿主。
    pub(crate) tray_host: Rc<RefCell<ManagedTrayHost>>,
    /// 与 `AppContext` 及已克隆 [`AppEventSender`] 共享的延迟绑定唤醒器槽位。
    pub(crate) waker: SharedAppWaker,
    /// 运行时级输入框光标闪烁与低功耗定时唤醒控制器。
    pub(crate) caret_blink: CaretBlinkController,
    /// 当前左键按下是否已被运行时托管的 `ScaleOsd` 胶囊捕获（用于配对消费释放事件）。
    pub(crate) scale_osd_captured_left: bool,
    /// 本帧声明的响应式 `PathPicker` 生效根键列表（供 `convergence_pass == 0` 同帧收敛）。
    pub(crate) registered_path_pickers: Vec<u64>,
    /// 本帧声明的 `PathPicker` 完整元数据表（供布局后收集外部拖放命中矩形与层级）。
    pub(crate) registered_path_pickers_meta: Vec<crate::path_picker_drop::RegisteredPathPickerMeta>,
    /// 最新一帧布局求解后收集到的可见、可编辑 `PathPicker` 外部拖放命中表。
    pub(crate) path_picker_drop_targets: Vec<crate::path_picker_drop::PathPickerDropTargetInfo>,
    /// 供宿主同步协议协商与模态隔离零阻塞查询的只读命中表句柄。
    pub(crate) path_picker_drop_targets_handle:
        crate::path_picker_drop::PathPickerDropTargetsHandle,
    /// 极速 Drop 竞态下挂起等待后台异步探测完成的 `PathPicker` 延迟回填请求。
    pub(crate) pending_path_picker_drop: Option<crate::path_picker_drop::PendingPathPickerDrop>,
    /// 最近一次 `PathPicker` 外部 Drop 路由执行的接受/拒绝回执。
    pub(crate) last_path_picker_drop_outcome:
        Option<crate::path_picker_drop::PathPickerDropOutcome>,
    pub(crate) last_inbound_drag_consumed_by_widget: bool,
    /// 本帧声明的 `PathPicker` 输入框键到生效根键映射（用于粘贴去引号与 Enter/Blur 规范化提交）。
    pub(crate) path_picker_inputs: FxHashMap<u64, u64>,
    /// 本帧声明的托管异步对话框 `PathPicker` 浏览按钮键到编排绑定映射。
    pub(crate) managed_path_pickers:
        FxHashMap<u64, crate::path_picker_dialog::ManagedPathPickerBinding>,
    /// 正在打开原生文件/目录对话框的 `PathPicker` 生效根键防重入表（值为可选 `append_subdir`）。
    pub(crate) in_flight_path_pickers: FxHashMap<u64, Option<String>>,
    /// 懒初始化的后台异步路径补全器（仅在显式启用 `fs_completion` 时创建工作线程，零 I/O 应用零开销）。
    pub(crate) path_completer: Option<crate::path_completion::AsyncPathCompleter>,
    /// 按根键缓存的最新异步补全结果 `(query_seq, query, suggestions)`，用于防乱序丢弃过期响应。
    pub(crate) path_completion_cache: FxHashMap<u64, (u64, String, Vec<String>)>,
    /// 本帧声明的 `PathPicker` 生效描述符快照（按根键索引，供键盘/点击/异步刷新复用）。
    pub(crate) path_picker_descs: FxHashMap<u64, unbound_widgets::PathPickerDesc>,
    /// 显式声明 `history_persist_key` 的 `PathPicker` 持久化历史缓存（零磁盘 I/O，经 `PersistedUiStateSnapshot::extensions` 导出/水合）。
    pub(crate) path_picker_persisted_history:
        std::collections::BTreeMap<unbound_widgets::PersistKey, Vec<String>>,
    /// 普通单行文本框最近一次触发 `on_commit` 的值缓存（用于 Blur 判重）。
    pub(crate) text_input_last_committed: FxHashMap<u64, String>,
    /// 最近一次通过 `FocusCause::Programmatic` 发起的聚焦请求键（用于抑制已有值 `PathPicker` 的自动全选）。
    pub(crate) last_programmatic_focus_key: Option<u64>,
    /// 宿主能力唯一事实源（构建期注入的只读运行时配置基座）。
    pub(crate) host_capabilities: crate::host_capabilities::HostCapabilities,
}

impl<A: Application> AppRuntime<A> {
    /// 构建运行时并初始化应用状态。
    pub fn new(app: A, viewport: Vec2) -> Self {
        Self::with_tray_backend(app, viewport, unbound_platform::default_tray_backend())
    }

    /// 使用显式宿主能力基座构建运行时并初始化应用状态。
    pub fn with_host_capabilities(
        app: A,
        viewport: Vec2,
        host_capabilities: crate::host_capabilities::HostCapabilities,
    ) -> Self {
        Self::with_tray_backend_and_host_capabilities(
            app,
            viewport,
            unbound_platform::default_tray_backend(),
            host_capabilities,
        )
    }

    /// 返回当前运行时持有的只读宿主能力表（跨子系统唯一事实源）。
    #[must_use]
    pub const fn host_capabilities(&self) -> &crate::host_capabilities::HostCapabilities {
        &self.host_capabilities
    }

    /// 返回当前运行时绑定的宿主形态预设。
    #[must_use]
    pub const fn host_profile(&self) -> crate::host_capabilities::HostProfile {
        self.host_capabilities.profile
    }

    /// 安装后台任务与托管系统托盘用于唤醒休眠事件循环的唤醒器。
    pub fn set_waker(&mut self, waker: Arc<dyn AppWaker>) {
        let tray_waker_target = Arc::clone(&waker);
        self.tray_host
            .borrow_mut()
            .set_waker(Some(Arc::new(move || {
                tray_waker_target.wake();
            })));
        let drag_wake_target = Arc::clone(&waker);
        let drag_wake = crate::splash::WakeHandle::new();
        drag_wake.set(Arc::new(move || {
            drag_wake_target.wake();
        }));
        self.external_drag_probe.set_wake_handle(drag_wake);
        self.waker.set(waker);
    }

    /// 更新指定托盘实例的上下文菜单呈现策略。
    pub fn set_menu_presentation_policy(
        &self,
        id: unbound_platform::TrayId,
        policy: TrayMenuPresentationPolicy,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_menu_presentation_policy(id, policy)
    }

    /// 返回当前底层托盘后端是否支持自定义上下文菜单渲染。
    #[must_use]
    pub fn supports_custom_menu(&self) -> bool {
        self.tray_host.borrow().supports_custom_menu()
    }

    /// 排空底层托盘后端积累的全部自定义上下文菜单弹出请求。
    #[must_use]
    pub fn drain_custom_menu_requests(&self) -> Vec<TrayCustomMenuRequest> {
        self.tray_host.borrow().drain_custom_menu_requests()
    }

    /// 宿主认领指定票据的自定义菜单弹出请求，阻止原生菜单超时回退。
    pub fn claim_custom_menu(
        &self,
        id: unbound_platform::TrayId,
        request_id: TrayMenuRequestId,
    ) -> bool {
        self.tray_host.borrow().claim_custom_menu(id, request_id)
    }

    /// 宿主主动退回指定票据的自定义菜单请求，立即触发原生菜单回退。
    pub fn reject_custom_menu(
        &self,
        id: unbound_platform::TrayId,
        request_id: TrayMenuRequestId,
    ) -> bool {
        self.tray_host.borrow().reject_custom_menu(id, request_id)
    }

    /// 将自定义菜单内选中的菜单项命令回传至托盘后端派发。
    pub fn dispatch_custom_menu_command(
        &self,
        id: unbound_platform::TrayId,
        menu_id: unbound_platform::TrayMenuId,
    ) -> bool {
        self.tray_host
            .borrow()
            .dispatch_custom_menu_command(id, menu_id)
    }

    /// 返回最近一次托盘上下文菜单呈现的结果记录。
    #[must_use]
    pub fn last_presentation_outcome(&self) -> Option<TrayMenuPresentationOutcome> {
        self.tray_host.borrow().last_presentation_outcome()
    }

    /// 记录最近一次托盘上下文菜单呈现的结果。
    pub fn record_presentation_outcome(&self, outcome: TrayMenuPresentationOutcome) {
        self.tray_host.borrow().record_presentation_outcome(outcome);
    }

    /// 供窗口运行器在自绘托盘菜单等独立表面中复用共享字体库与文本排版引擎。
    ///
    /// 注意：每个持有独立 `AtlasSet` 的窗口必须配对独立 `GlyphCache`，绝不与主窗混用。
    pub(crate) fn text_engine_mut(&mut self) -> &mut TextEngine {
        &mut self.text_engine
    }

    /// 返回中心化命令目录只读引用。
    #[must_use]
    pub const fn command_registry(&self) -> &CommandRegistry {
        &self.command_registry
    }

    /// 注册单条命令并重建运行时快捷键引擎。
    pub fn register_command(&mut self, meta: CommandMeta) {
        self.command_registry.register(meta);
        self.rebuild_shortcut_engine();
    }

    /// 注册框架内置标准交互组件默认命令集（严格遵循当前 [`HostCapabilities`] 分层裁剪）。
    pub fn register_builtin_commands(&mut self) {
        self.command_registry.register_builtin_widget_context();
        if self.host_capabilities.desktop_commands {
            self.command_registry.register_builtin_desktop_shell();
            if !self.host_capabilities.scale_osd {
                let _ = self.command_registry.unregister(&CommandId::new(
                    unbound_input::builtin_commands::VIEW_ZOOM_IN,
                ));
                let _ = self.command_registry.unregister(&CommandId::new(
                    unbound_input::builtin_commands::VIEW_ZOOM_OUT,
                ));
                let _ = self.command_registry.unregister(&CommandId::new(
                    unbound_input::builtin_commands::VIEW_ZOOM_RESET,
                ));
            }
        }
        self.rebuild_shortcut_engine();
    }

    /// 判断指定节点或其逻辑祖先/焦点祖先是否位于局部输入直通域内。
    #[must_use]
    pub(crate) fn is_node_or_ancestor_in_input_passthrough(&self, node: u64) -> bool {
        if node == 0 {
            return false;
        }
        if self.input_passthrough_nodes.contains(&node)
            || self
                .collector
                .focus_tree()
                .is_node_in_input_passthrough(FocusId::new(node))
        {
            return true;
        }
        if let Some(owner) = self.resolve_mounted_widget_key(node)
            && owner != node
            && (self.input_passthrough_nodes.contains(&owner)
                || self
                    .collector
                    .focus_tree()
                    .is_node_in_input_passthrough(FocusId::new(owner)))
        {
            return true;
        }
        if let Some(&world_id) = self.node_keys.get(&node) {
            let mut curr = world_id;
            for _ in 0..MAX_BUBBLE_DEPTH {
                let Some(data) = self.world.get(curr) else {
                    break;
                };
                if data.desc.key != 0
                    && (self.input_passthrough_nodes.contains(&data.desc.key)
                        || self
                            .collector
                            .focus_tree()
                            .is_node_in_input_passthrough(FocusId::new(data.desc.key)))
                {
                    return true;
                }
                if data.parent == curr {
                    break;
                }
                curr = data.parent;
            }
        }
        false
    }

    /// 判断给定指针命中目标与坐标是否落入局部输入直通域。
    #[must_use]
    pub(crate) fn is_pointer_in_input_passthrough(&self, node: Option<u64>, pos: Vec2) -> bool {
        if let Some(k) = node.filter(|&k| k != 0) {
            if self.is_node_or_ancestor_in_input_passthrough(k) {
                return true;
            }
            // 若命中了显式处于浮层内的非直通节点，禁止穿透回退到后方直通矩形。
            if self.ctx.overlay_nodes.borrow().contains(&k) {
                return false;
            }
        }
        self.input_passthrough_rects
            .iter()
            .any(|rect| rect.contains_point(pos))
    }

    /// 判断当前键盘事件是否处于局部输入直通域内（焦点位于直通域，或无焦点且指针悬停在直通域）。
    #[must_use]
    pub(crate) fn is_keyboard_input_passthrough_active(&self) -> bool {
        if let Some(fid) = self.ctx.focused_id() {
            return self.is_node_or_ancestor_in_input_passthrough(fid.raw());
        }
        self.is_pointer_in_input_passthrough(self.router.hover(), self.ctx.pointer)
    }

    /// 当前位置是否允许执行全局普通只读文本右键复制兜底。
    #[must_use]
    pub(crate) fn effective_text_context_menu_fallback(&self, node: u64, anchor: Vec2) -> bool {
        self.host_capabilities.text_context_menu_fallback
            && !self.is_pointer_in_input_passthrough(Some(node), anchor)
    }

    /// 当前位置是否允许 `Ctrl+滚轮` 回落执行全局 `step_ui_scale` 缩放。
    #[must_use]
    pub(crate) fn effective_ctrl_wheel_zoom_enabled(&self, node: Option<u64>, pos: Vec2) -> bool {
        self.host_capabilities.scale_osd
            && self.ctx.scale_osd_config().ctrl_wheel_zoom
            && !self.is_pointer_in_input_passthrough(node, pos)
    }

    /// 当前焦点上下文是否允许 `F6` / `Shift+F6` 地标焦点环切。
    #[must_use]
    pub(crate) fn effective_landmark_f6_enabled(&self) -> bool {
        self.host_capabilities.desktop_commands && !self.is_keyboard_input_passthrough_active()
    }

    /// 当前焦点上下文是否允许桌面外壳全局命令组生效。
    #[must_use]
    pub(crate) fn effective_desktop_commands_enabled(&self) -> bool {
        self.host_capabilities.desktop_commands && !self.is_keyboard_input_passthrough_active()
    }

    /// 当前无 UI 焦点且无模态时，是否应将裸 `Tab` / `Shift+Tab` 透传给宿主（而非抢占焦点）。
    #[must_use]
    pub(crate) fn effective_bare_surface_tab_passthrough(&self) -> bool {
        !self.effective_desktop_commands_enabled()
            && self.ctx.focused_raw().is_none()
            && !self.overlays.is_modal_active()
    }

    /// 判断目标节点是否属于显式可编辑输入控件（非密码且未禁复制）。
    #[must_use]
    pub(crate) fn is_explicit_editable_input_widget(
        &self,
        owner_key: Option<u64>,
        node: u64,
    ) -> bool {
        let key = owner_key.unwrap_or(node);
        if key == 0 {
            return false;
        }
        if let Some((_, widget)) = self.mounted_widgets.get(&key) {
            let any = widget.as_any();
            if let Some(desc) = any.downcast_ref::<unbound_widgets::TextInputDesc>() {
                return !desc.password && !desc.disabled && !desc.read_only;
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::TextAreaDesc>() {
                return !desc.disabled && !desc.read_only;
            }
            if let Some(desc) = any.downcast_ref::<unbound_widgets::CodeEditorDesc>() {
                return !desc.read_only;
            }
            if any.is::<unbound_widgets::SearchBoxDesc>()
                || any.is::<unbound_widgets::AddressBarDesc>()
                || any.is::<unbound_widgets::ComboboxDesc>()
            {
                return true;
            }
        }
        self.collector
            .focus_tree()
            .node(FocusId::new(key))
            .is_some_and(|n| matches!(n.text_input, unbound_input::TextInputMode::Active { .. }))
    }

    /// 返回增量键绑定覆盖表。
    #[must_use]
    pub const fn keymap_overrides(&self) -> &KeymapOverrides {
        &self.keymap_overrides
    }

    /// 整体替换增量键绑定覆盖表并重建引擎，同时触发变更回调。
    pub fn set_keymap_overrides(&mut self, overrides: KeymapOverrides) {
        self.keymap_overrides = overrides;
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
    }

    /// 增量修改单条命令的绑定；若命中全局无修饰左键保护则返回 `false`。
    pub fn apply_keymap_override(
        &mut self,
        id: CommandId,
        sequence: InputSequence,
        phase: TriggerPhase,
        context: Option<String>,
    ) -> bool {
        if is_forbidden_global_left_click(&sequence, phase, context.as_deref()) {
            return false;
        }
        self.keymap_overrides
            .set_binding(id, sequence, phase, context);
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
        true
    }

    /// 恢复单条命令至默认绑定。
    pub fn reset_keymap_override(&mut self, id: &CommandId) {
        self.keymap_overrides.reset_command(id);
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
    }

    /// 全局重置全部增量键绑定覆盖。
    pub fn reset_all_keymap_overrides(&mut self) {
        self.keymap_overrides.reset_all();
        self.rebuild_shortcut_engine();
        self.notify_keymap_overrides_changed();
    }

    /// 注册增量键绑定覆盖表变更回调（由宿主负责持久化）。
    pub fn on_keymap_overrides_changed(&mut self, cb: impl FnMut(&KeymapOverrides) + 'static) {
        self.on_keymap_override_changed = Some(Box::new(cb));
    }

    /// 解析当前所有生效绑定。
    #[must_use]
    pub fn effective_bindings(&self) -> Vec<EffectiveBinding> {
        self.command_registry
            .resolve_effective_bindings(&self.keymap_overrides)
    }

    /// 检测候选绑定与当前生效绑定集合之间的分级冲突。
    #[must_use]
    pub fn detect_command_conflicts(
        &self,
        candidate_id: &CommandId,
        candidate_seq: &InputSequence,
        candidate_phase: TriggerPhase,
        candidate_ctx: Option<&str>,
    ) -> Vec<ShortcutConflict> {
        let effective = self.effective_bindings();
        detect_conflicts(
            candidate_id,
            candidate_seq,
            candidate_phase,
            candidate_ctx,
            &effective,
        )
    }

    fn notify_keymap_overrides_changed(&mut self) {
        if let Some(ref mut cb) = self.on_keymap_override_changed {
            cb(&self.keymap_overrides);
        }
    }

    /// 将快捷键命中列表中的鼠标按键还原为 `PointerButton`，未显式携带时回退至锁定目标或当前按下的按键。
    fn resolve_consumed_mouse_button(
        &self,
        matches: &[unbound_input::ShortcutMatch<CommandId>],
    ) -> Option<PointerButton> {
        matches
            .iter()
            .find_map(|m| match m.chord.key {
                unbound_input::InputKey::Mouse(MouseButton::Left) => Some(PointerButton::Left),
                unbound_input::InputKey::Mouse(MouseButton::Right) => Some(PointerButton::Right),
                unbound_input::InputKey::Mouse(MouseButton::Middle) => Some(PointerButton::Middle),
                unbound_input::InputKey::Mouse(MouseButton::X1) => Some(PointerButton::Back),
                unbound_input::InputKey::Mouse(MouseButton::X2) => Some(PointerButton::Forward),
                _ => None,
            })
            .or_else(|| self.locked_pointer_target.as_ref().map(|(btn, _)| *btn))
            .or(self.active_pointer_down_button)
    }

    /// 构造带当前修饰键位的鼠标按键快捷键和弦。
    fn build_mouse_chord(&self, button: PointerButton) -> InputChord {
        let mut chord = InputChord::mouse(MouseButton::from(button));
        chord.ctrl = self.current_modifiers.ctrl;
        chord.shift = self.current_modifiers.shift;
        chord.alt = self.current_modifiers.alt;
        chord.meta = self.current_modifiers.meta;
        chord
    }

    /// 设置运行时内部字形缓存写入 GPU `AtlasSet` 时的起始层偏移（供外部自持独立字形缓存的宿主做层段隔离）。
    pub fn set_glyph_base_layer(&mut self, base_layer: u32) {
        self.glyph_cache.set_base_layer(base_layer);
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
    }

    /// 返回当前窗口的完整逻辑视口尺寸（未受停靠 DevTools 切分）。
    #[must_use]
    pub const fn full_viewport(&self) -> Vec2 {
        self.full_viewport
    }

    /// 只读访问运行时性能采集器（ADR-0071）。
    #[must_use]
    pub const fn performance(&self) -> &PerformanceCollector {
        &self.performance
    }

    /// 可变访问运行时性能采集器。
    pub fn performance_mut(&mut self) -> &mut PerformanceCollector {
        &mut self.performance
    }

    /// 注入或清除宿主可选的堆分配器统计提供者（例如已安装 `mimalloc` 全局分配器的宿主）。
    pub fn set_allocator_stats_provider(
        &mut self,
        provider: Option<Arc<dyn AllocatorStatsProvider>>,
    ) {
        self.allocator_stats_provider = provider;
    }

    /// 返回本帧冻结的纯宿主图元数量（已排除 F9 浮层、DevTools 高亮与停靠面板）。
    #[must_use]
    pub const fn host_primitive_count(&self) -> usize {
        self.host_primitive_count
    }

    /// 返回本帧冻结的纯宿主毛玻璃后景数量（已排除 F9 浮层与 DevTools 叠层）。
    #[must_use]
    pub const fn host_backdrop_count(&self) -> usize {
        self.host_backdrop_count
    }

    /// 返回最近一帧宿主内容区偏移（左侧停靠 DevTools 时非零，供像素历史扣除偏移）。
    #[must_use]
    pub const fn last_host_offset(&self) -> Vec2 {
        self.last_host_offset
    }

    /// 返回本帧冻结的纯宿主图元切片（已排除诊断覆盖层，供单帧渲染解剖与隔离统计消费）。
    #[must_use]
    pub fn host_primitives(&self) -> &[GpuPrimitiveInstance] {
        let end = self
            .host_primitive_count
            .min(self.collector.primitives.len());
        &self.collector.primitives[..end]
    }

    /// 返回本帧冻结的纯宿主字形实例数（已排除诊断覆盖层）。
    #[must_use]
    pub const fn host_glyph_count(&self) -> u32 {
        self.host_glyph_count
    }

    /// 返回当前字形图集（R8 + RGBA8）占用字节数。
    #[must_use]
    pub fn glyph_atlas_bytes(&self) -> u32 {
        u32::try_from(self.glyph_cache.atlas_memory_bytes()).unwrap_or(u32::MAX)
    }

    /// 返回最近一帧测量的 CPU 分阶段耗时（`render_ms` 由渲染运行器在提交后补齐）。
    #[must_use]
    pub const fn last_frame_cpu_timing(&self) -> CpuStageTiming {
        self.last_frame_cpu_timing
    }

    /// 估算框架可控子系统的 CPU 内存拆账（字节）。
    #[must_use]
    pub fn framework_ram_breakdown(&self) -> FrameworkRamBreakdown {
        let node_count = self.world.len() as u64;
        // 每节点含 ABI 描述、文本与布局缓存估算开销。
        let ui_world_bytes = node_count.saturating_mul(256);
        let layout_cache_bytes = node_count.saturating_mul(128);
        let glyph_cache_bytes = self.glyph_cache.atlas_memory_bytes();
        let scene_buffer_bytes = (self.collector.primitives.capacity() as u64
            + self.previous_primitives.capacity() as u64)
            .saturating_mul(core::mem::size_of::<GpuPrimitiveInstance>() as u64)
            .saturating_add(
                (self.collector.payloads.capacity() as u64
                    + self.previous_payloads.capacity() as u64)
                    .saturating_mul(core::mem::size_of::<GpuPayload>() as u64),
            )
            .saturating_add(
                (self.collector.transforms.capacity() as u64
                    + self.previous_transforms.capacity() as u64)
                    .saturating_mul(core::mem::size_of::<GpuTransform>() as u64),
            )
            .saturating_add(
                (self.collector.clips.capacity() as u64 + self.previous_clips.capacity() as u64)
                    .saturating_mul(core::mem::size_of::<GpuClipNode>() as u64),
            );
        let resource_cache_bytes = self.asset_hub.estimated_tracked_vram_bytes();
        FrameworkRamBreakdown {
            ui_world_bytes,
            layout_cache_bytes,
            glyph_cache_bytes,
            scene_buffer_bytes,
            resource_cache_bytes,
        }
    }

    /// 采集当前跨平台进程 RAM 与框架子系统账本。
    #[must_use]
    pub fn collect_ram_ledger(&self) -> RamLedger {
        let provider = self.allocator_stats_provider.as_deref();
        collect_ram_ledger(self.framework_ram_breakdown(), provider)
    }

    /// 将单帧真实遥测数据记录到采集器并同步至 [`AppContext`] 只读快照。
    ///
    /// 在 `Off` 态下仅记录时间戳后直接早退，绝不做深拷贝；
    /// 本方法绝不标脏或请求空闲重绘，避免监测器引发静止页面空转。
    pub fn record_frame_telemetry(&mut self, input: FrameTelemetryInput) {
        self.sync_performance_commands_from_ctx();
        if !self.performance.is_active() {
            self.performance.note_frame_timestamp(input.now_ms);
            self.ctx.perf_monitor_visible = false;
            self.sync_devtools_context_overrides();
            return;
        }
        self.performance.record_frame(input);
        self.ctx.performance_snapshot = self.performance.snapshot().clone();
        self.ctx.perf_monitor_visible = self.performance.is_overlay_visible();
        self.sync_devtools_context_overrides();
    }

    /// 供单窗（`window_runner`）与多窗（`multi_window`）渲染主循环共用的帧末遥测收口。
    ///
    /// 严格遵守三档按需采集契约：
    /// - `Off` 态彻底跳过快照拷贝、OS 内存探测、VRAM 预算查询、TLSF 拓扑导出与单帧解剖；
    /// - `Live` / `Recording` 态补齐 CPU 5 阶段耗时与宿主字形数，按 `>= 250ms` 节流刷新 RAM/VRAM 账本，
    ///   并按需响应一次性 `TlsfTopologySnapshot` 与 `FrameCaptureSnapshot` 采集请求。
    pub fn finish_gpu_frame_telemetry(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        swapchain_vram_bytes: u64,
        render_ms: f32,
        incremental_upload: bool,
    ) {
        let now_ms = self.ctx.time * 1000.0;
        self.sync_performance_commands_from_ctx();
        if !self.performance.is_active() {
            self.performance.note_frame_timestamp(now_ms);
            self.ctx.perf_monitor_visible = false;
            return;
        }

        let mut cpu = self.last_frame_cpu_timing;
        cpu.render_ms = render_ms.max(0.0);
        self.last_frame_cpu_timing = cpu;
        let work_ms = cpu.total_ms();

        let mut gpu_stats = renderer.last_stats();
        // 观察者效应硬隔离：无条件上报纯宿主图元基线计数，并对退役可见计数做上界钳位，
        // 防止空宿主场景下停靠 DevTools 与 F9 浮层污染宿主指标或出现 visible > submitted。
        let host_submitted = u32::try_from(self.host_primitive_count).unwrap_or(u32::MAX);
        gpu_stats.submitted = host_submitted;
        let (retired_visible_primitives, retired_draw_calls) = renderer.retired_draw_stats();
        let visible_primitives = retired_visible_primitives.min(host_submitted);
        let gpu_timing = renderer.last_retired_gpu_timing();
        let gpu_watermark = renderer.memory_watermark();
        let glyph_count = self.host_glyph_count;
        let glyph_atlas_bytes = self.glyph_atlas_bytes();

        self.record_frame_telemetry(FrameTelemetryInput {
            now_ms,
            work_ms,
            cpu,
            gpu_timing,
            gpu_stats,
            visible_primitives,
            retired_draw_calls,
            glyph_count,
            incremental_upload,
            gpu_watermark,
            glyph_atlas_bytes,
        });

        // 仅在录制会话进行中，或 DevTools 打开并停留在需要内存/显存账本的面板时才执行 OS/驱动查询，
        // 避免空闲或常规浏览期间每 250ms 同步阻塞主线程。
        let devtools_open = self.inspector.enabled();
        let dt_state = self.inspector.devtools();
        let needs_ram_sample = self.performance.is_recording()
            || (devtools_open
                && dt_state.active_panel == unbound_devtools::DevToolsPanel::Performance
                && dt_state.active_perf_view == unbound_devtools::PerformanceSubView::MemoryVram);
        let needs_vram_sample = needs_ram_sample
            || (devtools_open && dt_state.active_panel == unbound_devtools::DevToolsPanel::Vram);
        if (needs_ram_sample || needs_vram_sample) && self.performance.should_sample_memory(now_ms)
        {
            if needs_ram_sample {
                let ram = self.collect_ram_ledger();
                self.performance.update_ram_ledger(ram);
            }
            if needs_vram_sample {
                let ledger = renderer.memory_ledger(swapchain_vram_bytes);
                let vram = renderer
                    .gpu
                    .query_vram_telemetry(ledger.total_tracked_bytes());
                self.performance
                    .update_vram_ledger(VramLedgerSnapshot::from_gpu(ledger, vram));
            }
            self.performance.mark_memory_sampled(now_ms);
        }

        if self.performance.take_tlsf_topology_request() {
            let mut topology = unbound_gpu::TlsfTopologySnapshot::default();
            renderer.export_tlsf_topology(&mut topology);
            self.performance.store_tlsf_topology(topology);
        }
    }

    /// 设置 VRAM PNG 导出目标目录（测试或宿主配置使用）。
    pub fn set_vram_export_dir(&mut self, dir: Option<std::path::PathBuf>) {
        self.vram_export_dir = dir;
    }

    /// 返回当前生效的 VRAM PNG 导出目录（默认收归用户私有目录 `<runtime_base>/render-captures/<pid>/vram-exports/`）。
    #[must_use]
    pub fn vram_export_dir_or_default(&self) -> std::path::PathBuf {
        self.vram_export_dir
            .clone()
            .unwrap_or_else(|| self.render_captures.default_vram_export_dir())
    }

    /// 查询当前是否存在排队或进行中的异步 VRAM PNG 导出任务。
    #[must_use]
    pub fn has_active_vram_export(&self) -> bool {
        self.pending_vram_export.is_some()
            || self.active_vram_readback.is_some()
            || self.active_vram_encode_rx.is_some()
    }

    /// 排入指定资源 ID 的异步 PNG 导出请求，由下一轮 `sync_vram_inspector` 提交 GPU Blit 读回。
    pub fn queue_vram_png_export(&mut self, resource_id: u64) {
        self.pending_vram_export = Some(resource_id);
        self.inspector.devtools_mut().vram.export_state =
            unbound_devtools::VramExportState::InProgress { resource_id };
    }

    /// 采集 L1 `GpuVramInventorySnapshot` 并从宿主 `GlyphCache` / `IconAtlas` / `AssetHub` 注入语义标签与子项计数。
    pub fn collect_vram_inventory_l1(
        &self,
        renderer: &unbound_gpu::Renderer,
        swapchain_meta: unbound_gpu::vram_inventory::SwapchainVramMeta,
    ) -> unbound_gpu::vram_inventory::GpuVramInventorySnapshot {
        use unbound_gpu::vram_inventory::VramResourceKind;
        let mut snapshot = renderer.vram_inventory_snapshot(swapchain_meta);
        for res in &mut snapshot.resources {
            let page_pixels = u64::from(res.width)
                .saturating_mul(u64::from(res.height))
                .max(1);
            match res.kind {
                VramResourceKind::GlyphAtlasPage => {
                    if let Some(layer) = res.layer_index {
                        if layer >= unbound_icons::ICON_R8_BASE_LAYER {
                            let items = self.icon_atlas.packing_snapshot_r8(layer);
                            let used_px: u64 = items
                                .iter()
                                .map(|i| u64::from(i.phys_w) * u64::from(i.phys_h))
                                .sum();
                            res.debug_label = Some(format!("IconAtlas R8 Page {layer}"));
                            res.sub_item_count = items.len() as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        } else {
                            let items = self.glyph_cache.atlas.packing_snapshot_r8(layer);
                            let used_px: u64 = items
                                .iter()
                                .map(|(_, s)| u64::from(s.w) * u64::from(s.h))
                                .sum();
                            res.debug_label = Some(format!("GlyphAtlas R8 Page {layer}"));
                            res.sub_item_count = items.len() as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        }
                    }
                }
                VramResourceKind::ImageAtlasPage => {
                    if let Some(layer) = res.layer_index {
                        if layer >= unbound_icons::ICON_RGBA8_BASE_LAYER {
                            let items = self.icon_atlas.packing_snapshot_rgba8(layer);
                            let used_px: u64 = items
                                .iter()
                                .map(|i| u64::from(i.phys_w) * u64::from(i.phys_h))
                                .sum();
                            res.debug_label = Some(format!("IconAtlas RGBA8 Page {layer}"));
                            res.sub_item_count = items.len() as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        } else {
                            let asset_items = self.asset_hub.rgba_atlas_items_on_layer(layer);
                            let glyph_items = self.glyph_cache.atlas.packing_snapshot_rgba(layer);
                            let used_px: u64 = asset_items
                                .iter()
                                .map(|(_, _, _, sz)| {
                                    (sz.x.max(0.0) as u64) * (sz.y.max(0.0) as u64)
                                })
                                .sum::<u64>()
                                + glyph_items
                                    .iter()
                                    .map(|(_, s)| u64::from(s.w) * u64::from(s.h))
                                    .sum::<u64>();
                            res.debug_label = Some(format!("ImageAtlas RGBA8 Page {layer}"));
                            res.sub_item_count = (asset_items.len() + glyph_items.len()) as u32;
                            res.occupancy_ratio =
                                Some((used_px as f32 / page_pixels as f32).clamp(0.0, 1.0));
                        }
                    }
                }
                VramResourceKind::TileAtlasPage => {
                    if let Some(slot) = res.bindless_slot {
                        let items = self.asset_hub.tile_atlas().page_items_by_slot(slot);
                        if res.debug_label.is_none() {
                            res.debug_label = Some(format!("TileAtlas Page (slot {slot})"));
                        }
                        res.sub_item_count = items.len() as u32;
                    }
                }
                VramResourceKind::Bc7AtlasPage => {
                    if let Some(slot) = res.bindless_slot {
                        let items = self.asset_hub.bc7_page_items_by_slot(slot);
                        if res.debug_label.is_none() {
                            res.debug_label = Some(format!("Bc7Atlas Page (slot {slot})"));
                        }
                        res.sub_item_count = items.len() as u32;
                    }
                }
                VramResourceKind::ExternalTexture | VramResourceKind::Bc7ExternalImage => {
                    if let Some(slot) = res.bindless_slot
                        && let Some(label) = self.asset_hub.slot_debug_label(slot)
                    {
                        res.debug_label = Some(label.to_string());
                    }
                }
                VramResourceKind::ExternalBlurTexture => {
                    if let Some(slot) = res.bindless_slot {
                        if let Some(label) = self.asset_hub.slot_debug_label(slot) {
                            res.debug_label = Some(label.to_string());
                        } else if res.debug_label.is_none() {
                            res.debug_label = Some(format!("Blur Output (slot {slot})"));
                        }
                    }
                }
                VramResourceKind::VideoSurface => {
                    if let Some(slot) = res.bindless_slot {
                        if let Some(label) = self.asset_hub.slot_debug_label(slot) {
                            res.debug_label = Some(label.to_string());
                        } else if res.debug_label.is_none() {
                            res.debug_label = Some(format!("Video Surface (slot {slot})"));
                        }
                    }
                }
                _ => {}
            }
        }
        snapshot
    }

    /// 收集当前展开或选中的 L2 资源 ID 列表。
    fn collect_active_vram_l2_targets(&self) -> Vec<u64> {
        let vram = &self.inspector.devtools().vram;
        let mut ids: Vec<u64> = vram.expanded_pages.iter().copied().collect();
        if let Some(sel) = vram.selection {
            let sel_id = match sel {
                unbound_devtools::VramSelection::Resource(id)
                | unbound_devtools::VramSelection::SubItem {
                    resource_id: id, ..
                }
                | unbound_devtools::VramSelection::UncapPage(id) => Some(id),
                unbound_devtools::VramSelection::Category(_) => None,
            };
            if let Some(id) = sel_id
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        ids
    }

    /// 按需采集指定图集页的 L2 `Vec<VramSubItem>` 明细。
    pub fn collect_vram_sub_items_l2(
        &self,
        res: &unbound_gpu::vram_inventory::VramResourceSummary,
    ) -> Vec<unbound_gpu::vram_inventory::VramSubItem> {
        use unbound_gpu::vram_inventory::{VramResourceKind, VramSubItem, VramSubItemRect};
        match res.kind {
            VramResourceKind::GlyphAtlasPage => {
                let Some(layer) = res.layer_index else {
                    return Vec::new();
                };
                if layer >= unbound_icons::ICON_R8_BASE_LAYER {
                    self.icon_atlas
                        .packing_snapshot_r8(layer)
                        .into_iter()
                        .map(|item| VramSubItem {
                            label: format!("Icon {:?}", item.key),
                            pixel_rect: VramSubItemRect {
                                x: item.x,
                                y: item.y,
                                width: u32::from(item.phys_w),
                                height: u32::from(item.phys_h),
                            },
                            uv_rect: item.uv_rect,
                            bytes: u64::from(item.phys_w) * u64::from(item.phys_h),
                            meta: format!("{:?} L{}", item.format, item.layer),
                        })
                        .collect()
                } else {
                    self.glyph_cache
                        .atlas
                        .packing_snapshot_r8(layer)
                        .into_iter()
                        .map(|(key, slot)| VramSubItem {
                            label: format!("Glyph face:{} id:{}", key.face, key.glyph_id),
                            pixel_rect: VramSubItemRect {
                                x: slot.x,
                                y: slot.y,
                                width: slot.w,
                                height: slot.h,
                            },
                            uv_rect: slot.uv,
                            bytes: u64::from(slot.w) * u64::from(slot.h),
                            meta: format!(
                                "size_q4:{} w:{} sdf:{}",
                                key.size_q4, key.weight, key.sdf
                            ),
                        })
                        .collect()
                }
            }
            VramResourceKind::ImageAtlasPage => {
                let Some(layer) = res.layer_index else {
                    return Vec::new();
                };
                if layer >= unbound_icons::ICON_RGBA8_BASE_LAYER {
                    self.icon_atlas
                        .packing_snapshot_rgba8(layer)
                        .into_iter()
                        .map(|item| VramSubItem {
                            label: format!("Icon {:?}", item.key),
                            pixel_rect: VramSubItemRect {
                                x: item.x,
                                y: item.y,
                                width: u32::from(item.phys_w),
                                height: u32::from(item.phys_h),
                            },
                            uv_rect: item.uv_rect,
                            bytes: u64::from(item.phys_w) * u64::from(item.phys_h) * 4,
                            meta: format!("{:?} L{}", item.format, item.layer),
                        })
                        .collect()
                } else {
                    let rw = res.width.max(1) as f32;
                    let rh = res.height.max(1) as f32;
                    let mut out: Vec<VramSubItem> = self
                        .asset_hub
                        .rgba_atlas_items_on_layer(layer)
                        .into_iter()
                        .map(|(asset_id, label, uv, size)| {
                            let pw = size.x.round().max(1.0) as u32;
                            let ph = size.y.round().max(1.0) as u32;
                            VramSubItem {
                                label: label.map_or_else(
                                    || format!("Asset #{}", asset_id.raw()),
                                    str::to_string,
                                ),
                                pixel_rect: VramSubItemRect {
                                    x: (uv.origin.x * rw).round().max(0.0) as u32,
                                    y: (uv.origin.y * rh).round().max(0.0) as u32,
                                    width: pw,
                                    height: ph,
                                },
                                uv_rect: [uv.origin.x, uv.origin.y, uv.max().x, uv.max().y],
                                bytes: u64::from(pw) * u64::from(ph) * 4,
                                meta: format!("RGBA8 {}x{}", pw, ph),
                            }
                        })
                        .collect();
                    out.extend(
                        self.glyph_cache
                            .atlas
                            .packing_snapshot_rgba(layer)
                            .into_iter()
                            .map(|(key, slot)| VramSubItem {
                                label: format!("ColorGlyph face:{} id:{}", key.face, key.glyph_id),
                                pixel_rect: VramSubItemRect {
                                    x: slot.x,
                                    y: slot.y,
                                    width: slot.w,
                                    height: slot.h,
                                },
                                uv_rect: slot.uv,
                                bytes: u64::from(slot.w) * u64::from(slot.h) * 4,
                                meta: format!("size_q4:{} w:{}", key.size_q4, key.weight),
                            }),
                    );
                    out
                }
            }
            VramResourceKind::TileAtlasPage => {
                let Some(slot) = res.bindless_slot else {
                    return Vec::new();
                };
                self.asset_hub
                    .tile_atlas()
                    .page_items_by_slot(slot)
                    .into_iter()
                    .map(|item| VramSubItem {
                        label: item
                            .label
                            .map_or_else(|| format!("Tile #{}", item.cell_index), str::to_string),
                        pixel_rect: VramSubItemRect {
                            x: item.x,
                            y: item.y,
                            width: item.content_width,
                            height: item.content_height,
                        },
                        uv_rect: item.uv_bounds,
                        bytes: u64::from(item.content_width) * u64::from(item.content_height) * 4,
                        meta: format!("cell {}", item.cell_index),
                    })
                    .collect()
            }
            VramResourceKind::Bc7AtlasPage => {
                let Some(slot) = res.bindless_slot else {
                    return Vec::new();
                };
                self.asset_hub
                    .bc7_page_items_by_slot(slot)
                    .into_iter()
                    .map(|item| VramSubItem {
                        label: item.label.map_or_else(
                            || format!("BC7 Asset #{}", item.asset_id.raw()),
                            str::to_string,
                        ),
                        pixel_rect: VramSubItemRect {
                            x: item.x,
                            y: item.y,
                            width: item.width,
                            height: item.height,
                        },
                        uv_rect: item.uv_bounds,
                        bytes: item.vram_bytes,
                        meta: format!("BC7 {}x{}", item.width, item.height),
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// 将 `VramPreviewBinding` 映射为 GPU 只读回源描述符。
    fn vram_preview_source(
        binding: &unbound_devtools::VramPreviewBinding,
    ) -> Option<unbound_gpu::vram_inventory::ReadbackTextureSource> {
        use unbound_gpu::vram_inventory::{ReadbackTextureSource, VramResourceKind};
        match binding.kind {
            VramResourceKind::GlyphAtlasPage => {
                binding.layer_index.map(ReadbackTextureSource::AtlasR8Layer)
            }
            VramResourceKind::ImageAtlasPage => binding
                .layer_index
                .map(ReadbackTextureSource::AtlasRgba8Layer),
            _ => binding
                .bindless_slot
                .map(ReadbackTextureSource::ExternalSlot),
        }
    }

    /// 停靠模式下为当前帧发射的 VRAM 预览图元绑定瞬态 `u_atlas_rgba` 外部槽位并校验代次。
    pub fn prepare_docked_vram_preview(&mut self, renderer: &mut unbound_gpu::Renderer) -> bool {
        let Some((prim_idx, binding)) = self.pending_docked_vram_preview else {
            return false;
        };
        let frozen = self.inspector.devtools().vram.frozen;
        let expected_gen = self
            .inspector
            .vram_inventory()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == binding.resource_id))
            .map(|r| r.generation)
            .unwrap_or(0);
        let resolved = Self::vram_preview_source(&binding).and_then(|src| {
            let view = renderer.resolve_vram_preview_view(src)?;
            let live_gen = renderer.vram_resource_generation(src)?;
            Some((view, live_gen))
        });
        match resolved {
            Some((view, live_gen)) if !frozen || live_gen == expected_gen => {
                if let Ok(slot) = renderer.bind_vram_preview_view(view)
                    && let Some(prim) = self.collector.primitives.get_mut(prim_idx)
                {
                    prim.border_token_or_tex = slot;
                    return true;
                }
            }
            _ => {
                if frozen {
                    self.inspector
                        .mark_frozen_vram_resource_stale(binding.resource_id);
                }
                if let Some(prim) = self.collector.primitives.get_mut(prim_idx) {
                    prim.size = [0.0; 2];
                }
                let _ = renderer.wait_all_in_flight_and_unbind_preview();
            }
        }
        false
    }

    /// 返回当前窗口运行时已完成的 UI 帧序号（供崩溃面包屑与 GPU 恢复诊断记录真实帧号）。
    #[must_use]
    pub const fn frame_count(&self) -> u64 {
        self.frame_count
    }

    /// 独立窗口模式下解析当前帧 VRAM 预览绑定目标的宿主 `vk::ImageView` 与代次校验。
    pub fn resolve_undocked_vram_preview(
        &mut self,
        renderer: &unbound_gpu::Renderer,
        binding: Option<unbound_devtools::VramPreviewBinding>,
    ) -> Option<(
        crate::devtools_window::VramPreviewTargetKey,
        unbound_gpu::vk::ImageView,
    )> {
        let binding = binding?;
        let frozen = self.inspector.devtools().vram.frozen;
        let expected_gen = self
            .inspector
            .vram_inventory()
            .and_then(|inv| inv.resources.iter().find(|r| r.id == binding.resource_id))
            .map(|r| r.generation)
            .unwrap_or(0);
        let resolved = Self::vram_preview_source(&binding).and_then(|src| {
            let view = renderer.resolve_vram_preview_view(src)?;
            let live_gen = renderer.vram_resource_generation(src)?;
            Some((view, live_gen))
        });
        match resolved {
            Some((view, live_gen)) if !frozen || live_gen == expected_gen => Some((
                crate::devtools_window::VramPreviewTargetKey {
                    kind: binding.kind,
                    resource_id: binding.resource_id,
                    slot_or_layer: binding.bindless_slot.or(binding.layer_index).unwrap_or(0),
                    generation: live_gen,
                },
                view,
            )),
            _ => {
                if frozen {
                    self.inspector
                        .mark_frozen_vram_resource_stale(binding.resource_id);
                }
                None
            }
        }
    }

    /// 提交待处理的异步 PNG 导出任务，并轮询在途 GPU 读回与后台线程 PNG 编码落盘状态。
    fn poll_vram_export_tasks(&mut self, renderer: &mut unbound_gpu::Renderer) -> bool {
        let mut changed = false;

        // 1. 轮询后台 PNG 编码与写盘线程。
        if let Some(task) = self.active_vram_encode_rx.take() {
            match task.rx.try_recv() {
                Ok(Ok(path)) => {
                    let elapsed_ms = task
                        .started_at
                        .elapsed()
                        .as_millis()
                        .min(u128::from(u32::MAX)) as u32;
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Completed {
                            message: format!("{} ({elapsed_ms} ms)", path.display()),
                            frames_remaining: 180,
                        };
                    changed = true;
                }
                Ok(Err(err)) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: err,
                            frames_remaining: 180,
                        };
                    changed = true;
                }
                Err(crossbeam_channel::TryRecvError::Empty) => {
                    self.active_vram_encode_rx = Some(task);
                }
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: "PNG encoder worker disconnected".to_string(),
                            frames_remaining: 180,
                        };
                    changed = true;
                }
            }
        }

        // 2. 非阻塞轮询 GPU 异步 Blit 读回围栏。
        if let Some(mut readback) = self.active_vram_readback.take() {
            match renderer.poll_texture_readback(&mut readback.job) {
                Ok(Some(pixels)) => {
                    self.spawn_vram_png_encode(readback.output_path, readback.started_at, pixels);
                    changed = true;
                }
                Ok(None) => {
                    self.active_vram_readback = Some(readback);
                }
                Err(err) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: format!("{err:?}"),
                            frames_remaining: 180,
                        };
                    changed = true;
                }
            }
        }

        // 3. 若当前无在途读回与编码任务，启动排队的 PNG 导出请求。
        if self.active_vram_readback.is_none()
            && self.active_vram_encode_rx.is_none()
            && let Some(resource_id) = self.pending_vram_export.take()
        {
            match self.build_vram_readback_request(renderer, resource_id) {
                Ok((req, filename)) => match renderer.submit_texture_readback(req) {
                    Ok(job) => {
                        let output_path = self.vram_export_dir_or_default().join(filename);
                        self.active_vram_readback = Some(ActiveVramReadback {
                            job,
                            output_path,
                            started_at: std::time::Instant::now(),
                        });
                        self.inspector.devtools_mut().vram.export_state =
                            unbound_devtools::VramExportState::InProgress { resource_id };
                        changed = true;
                    }
                    Err(err) => {
                        self.inspector.devtools_mut().vram.export_state =
                            unbound_devtools::VramExportState::Failed {
                                message: format!("{err:?}"),
                                frames_remaining: 180,
                            };
                        changed = true;
                    }
                },
                Err(err) => {
                    self.inspector.devtools_mut().vram.export_state =
                        unbound_devtools::VramExportState::Failed {
                            message: err,
                            frames_remaining: 180,
                        };
                    changed = true;
                }
            }
        }

        changed
    }

    /// 查询当前是否存在尚未完成 GPU 围栏的在途 VRAM 离屏读回任务。
    #[must_use]
    pub fn has_active_vram_readback(&self) -> bool {
        self.active_vram_readback.is_some()
    }

    fn spawn_vram_png_encode(
        &mut self,
        out_path: std::path::PathBuf,
        started_at: std::time::Instant,
        pixels: unbound_gpu::vram_inventory::TextureReadbackResult,
    ) {
        let (tx, rx) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let res = (|| -> Result<Vec<u8>, String> {
                let mut out = Vec::new();
                {
                    let mut encoder = png::Encoder::new(&mut out, pixels.width, pixels.height);
                    encoder.set_color(png::ColorType::Rgba);
                    encoder.set_depth(png::BitDepth::Eight);
                    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
                    writer
                        .write_image_data(&pixels.rgba8)
                        .map_err(|e| e.to_string())?;
                }
                Ok(out)
            })()
            .and_then(|bytes| {
                if let Some(parent) = out_path.parent() {
                    crate::render_capture_store::ensure_private_dir(parent)
                        .map_err(|e| e.to_string())?;
                }
                crate::render_capture_store::write_private_file(&out_path, &bytes)
                    .map_err(|e| e.to_string())?;
                Ok(out_path)
            });
            let _ = tx.send(res);
        });
        self.active_vram_encode_rx = Some(ActiveVramEncodeTask { started_at, rx });
    }

    /// 在宿主触发 `reclaim_deferred` 前推进或短暂等待在途 VRAM 读回围栏完成，
    /// 消除独立读回围栏与主帧退役资源释放之间的跨围栏悬空引用窗口期。
    pub fn flush_active_vram_readback_before_reclaim(&mut self, renderer: &unbound_gpu::Renderer) {
        let Some(mut readback) = self.active_vram_readback.take() else {
            return;
        };
        let res = match renderer.poll_texture_readback(&mut readback.job) {
            Ok(Some(pixels)) => Ok(Some(pixels)),
            Ok(None) => renderer.wait_and_poll_texture_readback(&mut readback.job, 50_000_000),
            Err(err) => Err(err),
        };
        match res {
            Ok(Some(pixels)) => {
                self.spawn_vram_png_encode(readback.output_path, readback.started_at, pixels);
            }
            Ok(None) => {
                self.active_vram_readback = Some(readback);
            }
            Err(err) => {
                self.inspector.devtools_mut().vram.export_state =
                    unbound_devtools::VramExportState::Failed {
                        message: format!("{err:?}"),
                        frames_remaining: 180,
                    };
            }
        }
    }

    /// 根据当前 VRAM 检查器选中状态构造离屏采样 Blit 读回请求（支持子项裁切、通道滤镜与冻结代次校验）。
    fn build_vram_readback_request(
        &mut self,
        renderer: &unbound_gpu::Renderer,
        resource_id: u64,
    ) -> Result<(unbound_gpu::vram_inventory::TextureReadbackRequest, String), String> {
        let frozen = self.inspector.devtools().vram.frozen;
        let channel = self.inspector.devtools().vram.channel;
        let (mut req, expected_gen) = {
            let inv = self
                .inspector
                .vram_inventory()
                .ok_or_else(|| "VRAM inventory snapshot unavailable".to_string())?;
            let res = inv
                .resources
                .iter()
                .find(|r| r.id == resource_id)
                .ok_or_else(|| format!("VRAM resource {resource_id:#x} not found"))?;
            build_vram_readback_request_for_resource(res, channel)?
        };
        match renderer.vram_resource_generation(req.source) {
            Some(live_gen) if !frozen || live_gen == expected_gen => {}
            _ => {
                if frozen {
                    self.inspector.mark_frozen_vram_resource_stale(resource_id);
                }
                return Err(if frozen {
                    "Frozen VRAM resource was released or reallocated; export aborted".to_string()
                } else {
                    "Selected VRAM resource was released; export aborted".to_string()
                });
            }
        }
        let vram_state = &self.inspector.devtools().vram;
        let mut suffix = String::from("full");
        if let Some(unbound_devtools::VramSelection::SubItem {
            resource_id: sel_res,
            sub_item_index,
        }) = vram_state.selection
            && sel_res == resource_id
            && let Some(items) = self.inspector.vram_sub_items_for(resource_id)
            && let Some(sub) = items.get(sub_item_index as usize)
            && sub.pixel_rect.width > 0
            && sub.pixel_rect.height > 0
        {
            req.src_x = sub.pixel_rect.x;
            req.src_y = sub.pixel_rect.y;
            req.width = sub.pixel_rect.width;
            req.height = sub.pixel_rect.height;
            suffix = format!("sub{sub_item_index}");
        }
        let filename = format!("vram_{resource_id:016x}_{suffix}.png");
        Ok((req, filename))
    }

    /// 将 [`AppContext`] 中排队的监测器控制命令同步回 [`PerformanceCollector`]。
    pub(crate) fn sync_performance_commands_from_ctx(&mut self) {
        if self.ctx.pending_clear_custom_metrics {
            self.ctx.pending_clear_custom_metrics = false;
            self.performance.clear_custom_metrics();
        }
        for (label, value, detail) in self.ctx.pending_custom_metrics.drain(..) {
            self.performance.set_custom_metric(label, value, detail);
        }
        if let Some(vis) = self.ctx.pending_perf_visible.take() {
            let effective_vis = vis && self.host_capabilities.perf_overlay;
            self.performance.set_visible(effective_vis);
            if !effective_vis && self.focus.focused().is_some_and(is_perf_monitor_focus_id) {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        if let Some(corner) = self.ctx.pending_perf_corner.take() {
            self.performance.set_corner(corner);
        }
        if let Some(ct) = self.ctx.pending_perf_click_through.take() {
            self.performance.click_through = ct;
            if ct && self.focus.focused().is_some_and(is_perf_monitor_focus_id) {
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        self.ctx.perf_monitor_visible = self.performance.is_overlay_visible();
    }

    /// 开启或关闭每帧无头检查器通道。
    ///
    /// 开启时，每帧都会将 world 镜像为 `unbound_headless::Frame` 并运行五项检查器；
    /// 违规项会在检查器中显示为闪烁边框。这是调试开关，每帧需额外遍历整棵树。
    ///
    pub fn enable_debug_sanitizers(&mut self, enabled: bool) {
        self.debug_sanitizers = enabled;
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::PAINT;
    }

    /// 检查器通道当前是否启用。
    #[must_use]
    pub const fn debug_sanitizers_enabled(&self) -> bool {
        self.debug_sanitizers
    }

    /// 强制完整重建场景并重新上传所有缓存资源。
    pub fn request_full_rebuild(&mut self) {
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::ALL;
        self.glyph_cache.clear();
    }

    /// 设置根背景清屏 alpha（仅供兼容与自绘路径专用）。
    ///
    /// `0.0` 让窗口内容之外的区域完全透明；`1.0` 输出主题表面色。
    ///
    /// ### 语义优先级说明
    /// 该接口专供无原生后景意图时的传统兼容路径或自绘后景使用。
    /// 当窗口后景意图开启时（例如通过 [`Self::set_backdrop`] 设置了系统云母或亚克力等原生材质），
    /// 外观意图账本会根据后景计划自动派生对应的清屏 alpha（原生材质通常派生为 `0.0`），
    /// 此时本方法显式指定的值会被外观账本的派生值覆盖；仅在后景意图关闭时，本方法设置的
    /// 清屏 alpha 才会生效并传递至渲染器。
    pub fn set_clear_alpha(&mut self, alpha: f32) {
        self.clear_alpha = alpha.clamp(0.0, 1.0);
    }

    /// 当前根背景清屏 alpha。
    #[must_use]
    pub const fn clear_alpha(&self) -> f32 {
        self.clear_alpha
    }

    /// 当前交换链是否按预乘 alpha 创建。
    ///
    /// 只有它为 `true` 时，把根背景清屏 alpha 降到 0 才能让 DWM 材质透出；
    /// 为 `false` 时应继续走自绘后景，否则窗口会变成不透光的纯色壳。
    #[must_use]
    pub const fn premultiplied_surface(&self) -> bool {
        self.premultiplied_surface
    }

    /// 记录交换链的实际合成方式（由窗口运行器在创建交换链后写入）。
    pub(crate) fn set_premultiplied_surface(&mut self, supported: bool) {
        self.premultiplied_surface = supported;
    }

    /// 设置窗口后景材质意图。
    ///
    /// 传入 `Some(...)` 开启对应材质（云母、亚克力等）；传入 `None` 或 `Some(WindowBackdropMaterial::None)`
    /// 关闭后景恢复不透明。窗口运行器在每帧渲染前读取该值，通过外观意图账本按需向系统下发变更。
    pub fn set_backdrop(&mut self, backdrop: Option<WindowBackdropMaterial>) {
        self.backdrop_intent = AppearanceIntent::Material(backdrop);
        self.ctx.window_backdrop = backdrop;
        self.ctx.pending_backdrop = None;
    }

    /// 当前窗口后景材质意图（若当前为亚克力自定义色调等扩展意图则返回 `None`）。
    #[must_use]
    pub const fn backdrop(&self) -> Option<WindowBackdropMaterial> {
        match self.backdrop_intent {
            AppearanceIntent::Material(mat) => mat,
            AppearanceIntent::AccentTint(_) | AppearanceIntent::Selection { .. } => None,
        }
    }

    /// 设置窗口后景效果强度（`0.0..=1.0`，默认 `1.0`；非有限值自动回退 `1.0` 并钳制）。
    ///
    /// 原生后景路径会同步派生连续 `clear_alpha = 1.0 - strength` 并经外观账本下发至渲染器，
    /// 零交换链重建且 `0.0` 时保留系统材质通道防止闪烁。
    pub fn set_backdrop_strength(&mut self, strength: f32) {
        let sanitized = unbound_backdrop::sanitize_backdrop_strength(strength);
        self.backdrop_strength = sanitized;
        self.ctx.backdrop_strength = sanitized;
        self.ctx.pending_backdrop_strength = None;
    }

    /// 当前窗口后景效果强度（`0.0..=1.0`）。
    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    /// 设置亚克力自定义色调后景（走 accent policy 通道，ABGR 格式）。
    #[cfg(test)]
    pub(crate) fn set_accent_tint(&mut self, argb: u32) {
        self.backdrop_intent = AppearanceIntent::AccentTint(argb);
    }

    /// 设置完整后景选择意图。
    #[cfg(test)]
    pub(crate) fn set_backdrop_selection(
        &mut self,
        selection: unbound_backdrop::BackdropSelection,
    ) {
        self.backdrop_intent = AppearanceIntent::Selection {
            selection,
            accent_tint: None,
        };
    }

    /// 设置底层外观意图。
    #[cfg(test)]
    pub(crate) fn set_backdrop_intent(&mut self, intent: AppearanceIntent) {
        self.backdrop_intent = intent;
    }

    /// 当前底层外观意图。
    #[must_use]
    pub(crate) const fn backdrop_intent(&self) -> AppearanceIntent {
        self.backdrop_intent
    }

    /// 距离下一个定时器触发的剩余时间，供 host 的 `ControlFlow` 使用。
    #[must_use]
    pub fn next_wake_in(&self) -> Option<Duration> {
        let now_ms = self.now_ms();
        let timer_wake = self
            .timers
            .next_deadline_ms()
            .map(|deadline| Duration::from_millis(deadline.saturating_sub(now_ms)));
        let auto_scroll_wake = (self.is_auto_scrolling_moving()
            || self.is_edge_autoscroll_moving())
        .then_some(Duration::from_millis(8));
        let nested_hover_wake = self
            .active_address_bars
            .iter()
            .map(|bar| &bar.shortcut_popover)
            .chain(
                self.active_search_boxes
                    .iter()
                    .map(|sb| &sb.shortcut_popover),
            )
            .chain(
                self.active_context_menus
                    .iter()
                    .filter(|menu| menu.has_footer_popover)
                    .map(|menu| &menu.footer_popover),
            )
            .chain(self.address_bar_hover_popovers.values())
            .chain(self.search_box_hover_popovers.values())
            .chain(self.context_menu_hover_popovers.values())
            .filter(|state| state.open)
            .filter_map(|state| state.close_deadline_ms)
            .min()
            .map(|deadline| Duration::from_millis(deadline.saturating_sub(now_ms)));
        let caret_blink_wake = self.caret_blink.next_wake_in(now_ms);
        let avoidance_anim_wake = self
            .has_active_avoidance_animations
            .then_some(Duration::from_millis(8));
        let resize_settle_wake = self
            .resize_settle_deadline_ms
            .map(|deadline| Duration::from_millis(deadline.saturating_sub(now_ms)));
        let render_capture_wake = self
            .render_captures
            .next_poll_deadline()
            .map(|deadline| deadline.saturating_duration_since(Instant::now()));
        let discrete_anim_wake = self.animation_demand.borrow().discrete_wake_in();
        let loading_discrete_wake = self
            .active_content_animations
            .borrow()
            .loading_discrete_wake;
        let icon_motion_discrete_wake = self.icon_motions.next_discrete_wake_in();
        let preview_capture_wake = self
            .active_preview_scheduler
            .next_wake_in(self.time * 1000.0);
        [
            timer_wake,
            auto_scroll_wake,
            nested_hover_wake,
            caret_blink_wake,
            avoidance_anim_wake,
            resize_settle_wake,
            render_capture_wake,
            discrete_anim_wake,
            loading_discrete_wake,
            icon_motion_discrete_wake,
            preview_capture_wake,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// 返回窗口级统一骨架扫光相位 `[0.0, 1.0)`。
    #[must_use]
    pub const fn shimmer_phase(&self) -> f32 {
        self.shimmer_phase
    }

    /// 返回窗口级统一加载环旋转相位 `[0.0, 1.0)`。
    #[must_use]
    pub const fn spinner_phase(&self) -> f32 {
        self.spinner_phase
    }

    /// 主动向运行时上报当前帧的声明式动画需求（ADR-0107）。
    pub fn request_animation_demand(&self, demand: AnimationDemand) {
        self.animation_demand.borrow_mut().request(demand);
    }

    /// 返回当前是否存在活跃的连续动画或未收敛视觉过渡，需要 `FramePacer` 维持节拍唤醒（ADR-0107）。
    ///
    /// 离散单次定时任务（如 `CaretBlink`、`PendingDelay` 或 `AnimationDemand::After`）不置位此标志，
    /// 仅通过 [`Self::next_wake_in`] 精确唤醒。
    #[must_use]
    pub fn has_active_animations(&self) -> bool {
        self.animation_demand.borrow().has_continuous()
            || !self.active_tick_widgets.is_empty()
            || self.active_content_animations.borrow().has_continuous
            || self.last_tick_keep_animating
            || self.last_tick_app_animating
            || self.ctx.is_scale_osd_animating()
            || self.has_active_avoidance_animations
            || self.is_auto_scrolling_moving()
            || self.is_edge_autoscroll_moving()
            || self.exploded_view.is_animating()
            || self.layout_transitions.has_active_animations()
            || (self.inspector.enabled()
                && self.inspector.devtools().has_active_layout_transitions())
            || self.overlay_motion.has_active_animations()
            || self.icon_motions.has_continuous_animations()
    }

    /// 只读访问窗口级稀疏托管图标微动效控制器（用于观测托管槽位数、LRU 配额与休眠状态）。
    #[must_use]
    pub const fn icon_motions(&self) -> &crate::icon_motion::IconMotionController {
        &self.icon_motions
    }

    /// 返回上一帧是否实际执行了 Taffy 布局求解（用于 Tier 1 ZeroLayout 契约验证与性能观测）。
    #[must_use]
    pub fn last_frame_ran_layout(&self) -> bool {
        self.last_frame_ran_layout
    }

    /// 返回当前是否存在活跃的 FLIP 布局过渡或退场 Ghost。
    #[must_use]
    pub fn has_active_layout_transitions(&self) -> bool {
        self.layout_transitions.has_active_animations()
    }

    /// 查询由运行时托管的可折叠分栏、侧栏、Presence 状态机或动态多栏当前是否处于活跃过渡态。
    #[must_use]
    pub fn is_pane_transitioning(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        store
            .get::<CollapsiblePaneRuntimeState>(key)
            .is_some_and(CollapsiblePaneRuntimeState::is_transitioning)
            || store
                .get::<PresenceRuntimeState>(key)
                .is_some_and(PresenceRuntimeState::is_transitioning)
            || store
                .get::<DynamicSplitPanesRuntimeState>(key)
                .is_some_and(DynamicSplitPanesRuntimeState::is_transitioning)
    }

    /// 查询由运行时托管的可折叠面板或 Presence 状态机当前归一化展开进度（`0.0..=1.0`）。
    #[must_use]
    pub fn collapsible_pane_progress(&self, key: u64) -> Option<f32> {
        let store = self.widget_state.borrow();
        store
            .get::<CollapsiblePaneRuntimeState>(key)
            .map(CollapsiblePaneRuntimeState::progress)
            .or_else(|| {
                store
                    .get::<PresenceRuntimeState>(key)
                    .map(PresenceRuntimeState::progress)
            })
    }

    /// 查询由运行时托管的 [`unbound_widgets::DrawerState`] 当前展开度（`0.0..=1.0`）。
    #[must_use]
    pub fn drawer_openness(&self, key: u64) -> Option<f32> {
        let store = self.widget_state.borrow();
        store
            .get::<unbound_widgets::DrawerState>(key)
            .map(unbound_widgets::DrawerState::openness)
    }

    /// 返回指定 FLIP 作用域当前活跃重排/入场条目数。
    #[must_use]
    pub fn active_layout_transition_item_count(&self, scope_key: u64) -> usize {
        self.layout_transitions.active_item_count(scope_key)
    }

    /// 返回指定 FLIP 作用域当前活跃退场 Ghost 条目数。
    #[must_use]
    pub fn active_layout_transition_ghost_count(&self, scope_key: u64) -> usize {
        self.layout_transitions.active_ghost_count(scope_key)
    }

    /// 查询指定 `(scope_key, item_key)` 当前帧的 FLIP 变换与不透明度。
    #[must_use]
    pub fn layout_transition_item_transform(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<unbound_anim::LayoutItemTransform> {
        self.layout_transitions.item_transform(scope_key, item_key)
    }

    /// 查询指定 `(scope_key, item_key)` 当前帧的 FLIP 过渡类型。
    #[must_use]
    pub fn layout_transition_item_kind(
        &self,
        scope_key: u64,
        item_key: u64,
    ) -> Option<unbound_anim::LayoutTransitionKind> {
        self.layout_transitions
            .item_transition_kind(scope_key, item_key)
    }

    /// 若当前连续动画仅请求了有限目标帧率（`AnimationDemand::AtFps`），返回该目标 FPS。
    #[must_use]
    pub fn animation_demand_fps(&self) -> Option<u32> {
        self.animation_demand.borrow().target_fps()
    }

    /// 配置运行时输入框光标闪烁半周期（毫秒；传入 `0` 表示常亮不闪烁，默认 `530ms`）。
    pub fn set_caret_blink_period_ms(&mut self, period_ms: u64) {
        let now_ms = self.now_ms();
        if self.caret_blink.set_period_ms(period_ms, now_ms) {
            self.mark(DirtyFlags::PAINT);
        }
    }

    /// 查询当前配置的输入框光标闪烁半周期（毫秒）。
    #[must_use]
    pub const fn caret_blink_period_ms(&self) -> u64 {
        self.caret_blink.period_ms()
    }

    /// 轮询输入框光标闪烁相位翻转：仅跨过半周期边界时触发纯重绘，绝不拉高持续动画节拍。
    fn poll_caret_blink(&mut self) -> DirtyFlags {
        let now_ms = self.now_ms();
        if self.caret_blink.poll(now_ms) {
            self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    /// 在即时键入、按键、IME 或指针交互时归零光标闪烁相位，确保光标立即常亮。
    fn reset_caret_blink_on_interaction(&mut self) -> DirtyFlags {
        let now_ms = self.now_ms();
        if self.caret_blink.reset(now_ms) {
            self.mark(DirtyFlags::PAINT);
            DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    /// 归约后台任务投递的所有结果（含极速外部 Drop 异步探测完成后的 `PathPicker` 延迟回填与悬停 HUD 刷新）。
    pub fn poll_async(&mut self) -> DirtyFlags {
        let mut flags = self.poll_pending_path_picker_drop();
        if (self.managed_external_drag_hud.is_some() || self.global_drag_state.is_external_drag())
            && let Some(snapshot) = self.external_drag_probe.handle().try_snapshot()
            && snapshot.completed
            && snapshot.generation_id != self.last_seen_external_drag_probe_gen
        {
            self.last_seen_external_drag_probe_gen = snapshot.generation_id;
            if !self.backfill_external_probe_into_global_drag_state(&snapshot) {
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            flags = flags.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        while let Ok(event) = self.async_rx.try_recv() {
            flags = flags.merge(self.dispatch(event));
        }
        flags
    }

    /// 推进地址栏与搜索框二级快捷键悬停浮层的宽限期计时器，超时关闭时标记重建与重绘。
    fn poll_nested_hover_popovers(&mut self) -> DirtyFlags {
        let now_ms = self.now_ms();
        let mut changed = false;
        for state in self.address_bar_hover_popovers.values_mut() {
            if state.tick(now_ms) {
                changed = true;
            }
        }
        for bar in &mut self.active_address_bars {
            if let Some(&synced) = self.address_bar_hover_popovers.get(&bar.bar_key) {
                if bar.shortcut_popover.open != synced.open {
                    changed = true;
                }
                bar.shortcut_popover = synced;
            } else if bar.shortcut_popover.tick(now_ms) {
                changed = true;
            }
        }
        for state in self.search_box_hover_popovers.values_mut() {
            if state.tick(now_ms) {
                changed = true;
            }
        }
        for sb in &mut self.active_search_boxes {
            if let Some(&synced) = self.search_box_hover_popovers.get(&sb.box_key) {
                if sb.shortcut_popover.open != synced.open {
                    changed = true;
                }
                sb.shortcut_popover = synced;
            } else if sb.shortcut_popover.tick(now_ms) {
                changed = true;
            }
        }
        for state in self.context_menu_hover_popovers.values_mut() {
            if state.tick(now_ms) {
                changed = true;
            }
        }
        for menu in &mut self.active_context_menus {
            if !menu.has_footer_popover {
                continue;
            }
            if let Some(&synced) = self.context_menu_hover_popovers.get(&menu.owner_key) {
                if menu.footer_popover.open != synced.open {
                    changed = true;
                }
                menu.footer_popover = synced;
            } else if menu.footer_popover.tick(now_ms) {
                changed = true;
            }
        }
        if changed {
            self.force_rebuild = true;
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    /// 返回受控 `Select` 提交后在下一帧被旧 `initial_selection` 覆盖回弹的累计诊断次数。
    #[must_use]
    pub const fn select_controlled_rollback_count(&self) -> u64 {
        self.select_controlled_rollback_count
    }

    /// 返回最近一帧登记在 `bound_action_keys` 中但未产出任何 `HitRegion` 的动作键列表（升序排列）。
    ///
    /// 常见成因包括“先创建容器、后调用 `bind_action`”的错序，或目标容器被显式标记为
    /// `NodeFlags::POINTER_THROUGH` / 在本帧条件跳过。
    #[must_use]
    pub fn unhit_bound_action_keys(&self) -> &[u64] {
        &self.unhit_bound_action_keys
    }

    /// 按键访问单个局部状态值。
    pub fn with_state<T: Default + Send + Sync + 'static, R>(
        &mut self,
        key: u64,
        f: impl FnOnce(&mut T) -> R,
    ) -> R {
        let mut store = self.widget_state.borrow_mut();
        f(store.entry(key))
    }

    /// 局部状态池，供测试或需要检查它的 host 使用。
    #[must_use]
    pub fn state_store(&self) -> core::cell::Ref<'_, WidgetStateStore> {
        self.widget_state.borrow()
    }

    /// 按键返回控件的世界坐标矩形。
    ///
    /// 已发射的 [`UiWidget`] 优先从挂载表读取；行内文本、容器表面等纯声明式节点
    /// 不会进入挂载表，此时回退到布局树按 key 查询，保证无头体检也能观测其矩形。
    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        self.mounted_widgets
            .get(&key)
            .map(|(rect, _)| *rect)
            .or_else(|| live_sub_widget_rect(&self.sub_widget_rects, self.layout_revision, key))
            .or_else(|| {
                self.node_keys
                    .get(&key)
                    .and_then(|node| self.world.get(*node))
                    .map(|node| node.world_rect)
            })
    }

    /// Captures and rasterizes a `K = 3` multi-selection drag snapshot composite
    /// onto an offscreen [`unbound_gpu::SharedSnapshotTexture`] using the source
    /// `Renderer` with transparent `RGBA(0, 0, 0, 0)` clear and optional right/bottom
    /// alpha feathering.
    ///
    /// # Errors
    /// Returns [`unbound_gpu::GpuError`] if GPU allocation or offscreen rendering fails.
    pub fn rasterize_drag_snapshot_offscreen(
        &self,
        renderer: &mut unbound_gpu::Renderer,
        primary_key: u64,
        secondary_keys: &[u64],
        total_selected: usize,
        config: &unbound_widgets::DragSnapshotCompositeConfig,
        dpi_scale: f32,
    ) -> Result<Option<unbound_gpu::SharedSnapshotTexture>, unbound_gpu::GpuError> {
        let Some(composite) = self.capture_drag_snapshot_composite(
            primary_key,
            secondary_keys,
            total_selected,
            config,
        ) else {
            return Ok(None);
        };
        rasterize_drag_snapshot_composite(renderer, &composite, dpi_scale).map(Some)
    }

    /// 挂接进程级跨窗共享托管 [`SnapshotCachePool`]（ADR-0133）。
    ///
    /// 若此前已挂接其他快照池，会先释放本窗口在旧池上的全部 Bindless 槽位。
    pub fn attach_snapshot_cache_pool(&mut self, pool: SnapshotCachePool) {
        if let Some(mut old) = self.snapshot_cache_pool.take() {
            old.release_all(&mut self.asset_hub);
        }
        self.snapshot_pool_last_observed_purge_epoch = pool.purge_epoch();
        self.snapshot_pool_last_observed_effective_budget = pool.effective_max_bytes();
        self.snapshot_last_viewport_bucket = Some(viewport_to_bucket([
            self.full_viewport.x,
            self.full_viewport.y,
        ]));
        self.snapshot_last_dpi_bucket = Some(dpi_scale_to_bucket(self.ctx.effective_scale()));
        self.active_preview_scheduler.reset();
        self.snapshot_cache_pool = Some(WindowSnapshotPoolBinding::new(pool));
    }

    /// 解除当前窗口的托管 [`SnapshotCachePool`] 挂接并释放本窗已绑定的全部快照槽位。
    pub fn detach_snapshot_cache_pool(&mut self) {
        self.active_preview_scheduler.reset();
        self.active_preview_capture_targets.clear();
        self.pending_post_frame_roi_capture = None;
        if let Some(mut old) = self.snapshot_cache_pool.take() {
            old.release_all(&mut self.asset_hub);
        }
    }

    /// 返回当前窗口挂接的跨窗共享 [`SnapshotCachePool`] 只读引用。
    #[must_use]
    pub fn snapshot_cache_pool(&self) -> Option<&SnapshotCachePool> {
        self.snapshot_cache_pool.as_ref().map(|b| b.pool())
    }

    /// 判断是否存在与给定逻辑 ROI 重叠且正处于入场/切换转场动画中的 [`ContentTransitionHostState`]。
    ///
    /// 在透明清屏（如 Windows 11 Mica `clear_alpha = 0.0`）叠加 `SingleEnter` / 淡入转场首帧时，
    /// 新页面不透明度从 `0.0` 起步，若此时立即 ROI Blit 会把全透明空白帧写入热快照池；
    /// 跳过转场中的目标并在转场收敛至 `opacity = 1.0` 的首帧自动补捕即可获得清晰快照。
    fn has_animating_content_transition_overlapping_roi(&self, roi_logical: [f32; 4]) -> bool {
        let content_hosts = self
            .active_content_animations
            .borrow()
            .content_hosts
            .clone();
        if content_hosts.is_empty() {
            return false;
        }
        let rx0 = roi_logical[0];
        let ry0 = roi_logical[1];
        let rx1 = rx0 + roi_logical[2].max(0.0);
        let ry1 = ry0 + roi_logical[3].max(0.0);
        let store = self.widget_state.borrow();
        content_hosts.into_iter().any(|host_key| {
            let is_anim = store
                .get::<ContentTransitionHostState>(host_key)
                .is_some_and(|st| st.transition().is_animating());
            if !is_anim {
                return false;
            }
            match self.widget_rect(host_key) {
                Some(rect) => {
                    let hx0 = rect.origin.x;
                    let hy0 = rect.origin.y;
                    let hx1 = hx0 + rect.width().max(0.0);
                    let hy1 = hy0 + rect.height().max(0.0);
                    hx0 < rx1 && hx1 > rx0 && hy0 < ry1 && hy1 > ry0
                }
                None => true,
            }
        })
    }

    /// 返回内置实时悬停预览调度器下一次尾帧补捕的绝对单调时间戳（毫秒）；静止停表时为 `None`。
    #[must_use]
    pub fn active_preview_next_deadline_ms(&self) -> Option<f64> {
        self.active_preview_scheduler.next_deadline_ms()
    }

    /// 将本窗口已绑定的快照句柄与共享 [`SnapshotCachePool`] 同步（释放已淘汰/清零槽位、原位覆写更新槽位）。
    pub fn sync_snapshot_cache_pool(&mut self) -> WindowSnapshotSyncReport {
        let Some(binding) = self.snapshot_cache_pool.as_mut() else {
            return WindowSnapshotSyncReport::default();
        };
        let report = binding.sync_with_asset_hub(&mut self.asset_hub);
        if report.overwritten_in_place > 0 {
            self.invalidate_paint();
        }
        if report.released_handles > 0 || report.reset_for_device_lost {
            self.mark(DirtyFlags::PAINT);
        }
        report
    }

    /// 统一解析三层预览来源（L1 托管热快照 / L2 静态标准 SDR 外部纹理零拷贝 / L3 元数据兜底）。
    pub fn resolve_preview_source(
        &mut self,
        key: SnapshotCacheKey,
        l2_candidate: Option<ExternalTextureHandle>,
    ) -> ResolvedPreviewTexture {
        if let Some(binding) = self.snapshot_cache_pool.as_mut() {
            return binding.resolve_preview_source(key, l2_candidate, &mut self.asset_hub);
        }
        if let Some(ext_handle) = l2_candidate
            && let Some(slot) = self.asset_hub.query_static_sdr_preview_slot(ext_handle)
        {
            return ResolvedPreviewTexture::L2StaticSdrExternal(slot);
        }
        ResolvedPreviewTexture::L3MetadataFallback
    }

    /// 计算「与目标 ROI 相交且 `z < max_z_cutoff` 的内容层轻量修订指纹」（ADR-0133）。
    ///
    /// 覆盖 `Canvas`、`Flow` 图元、内容层毛玻璃背板、`CustomViewport` 与视频帧上传，
    /// 并与可选显式 `content_revision` 合并；严格排除 `z >= cutoff` 浮层变化、辅助表索引漂移
    /// 与 `sync_snapshot_cache_pool` 重绑引起的纯 `PAINT` 重绘，杜绝自激重捕循环。
    #[must_use]
    pub fn compute_active_preview_content_revision(
        &self,
        target: &ActivePreviewCaptureTarget,
    ) -> u64 {
        #[inline]
        fn fnv1a_bytes(mut h: u64, bytes: &[u8]) -> u64 {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01B3);
            }
            h
        }
        #[inline]
        fn fnv1a_u32(h: u64, v: u32) -> u64 {
            fnv1a_bytes(h, &v.to_le_bytes())
        }
        #[inline]
        fn fnv1a_u64(h: u64, v: u64) -> u64 {
            fnv1a_bytes(h, &v.to_le_bytes())
        }
        #[inline]
        fn fnv1a_f32(h: u64, v: f32) -> u64 {
            // 归一化 -0.0 到 +0.0，避免浮点符号零抖动误触脏检测。
            let bits = if v == 0.0 { 0u32 } else { v.to_bits() };
            fnv1a_u32(h, bits)
        }
        #[inline]
        fn hash_transform(mut h: u64, t: &unbound_gpu::data::GpuTransform) -> u64 {
            for v in t.linear {
                h = fnv1a_f32(h, v);
            }
            for v in t.translation {
                h = fnv1a_f32(h, v);
            }
            h = fnv1a_f32(h, t.scale_hint);
            fnv1a_u32(h, t.flags)
        }
        #[inline]
        fn hash_clip(mut h: u64, c: &unbound_gpu::data::GpuClipNode) -> u64 {
            for v in c.aabb_clip {
                h = fnv1a_f32(h, v);
            }
            for v in c.rounded_clip_0 {
                h = fnv1a_f32(h, v);
            }
            for v in c.rounded_clip_1 {
                h = fnv1a_f32(h, v);
            }
            for v in c.radii_0 {
                h = fnv1a_u32(h, u32::from(v));
            }
            for v in c.radii_1 {
                h = fnv1a_u32(h, u32::from(v));
            }
            for v in c.corner_n {
                h = fnv1a_f32(h, v);
            }
            h
        }
        #[inline]
        fn hash_payload(mut h: u64, p: &unbound_gpu::data::GpuPayload) -> u64 {
            for v in p.p0 {
                h = fnv1a_f32(h, v);
            }
            for v in p.p1 {
                h = fnv1a_f32(h, v);
            }
            for v in p.p2 {
                h = fnv1a_f32(h, v);
            }
            h = fnv1a_f32(h, p.line_width);
            h = fnv1a_u32(h, p.extra);
            fnv1a_u32(h, p.flags)
        }
        #[inline]
        fn hash_primitive_resolved(
            mut h: u64,
            prim: &GpuPrimitiveInstance,
            transforms: &[GpuTransform],
            clips: &[GpuClipNode],
            payloads: &[GpuPayload],
        ) -> u64 {
            h = fnv1a_u32(h, prim.chunk_id[0] as u32);
            h = fnv1a_u32(h, prim.chunk_id[1] as u32);
            h = fnv1a_f32(h, prim.local_pos[0]);
            h = fnv1a_f32(h, prim.local_pos[1]);
            h = fnv1a_f32(h, prim.size[0]);
            h = fnv1a_f32(h, prim.size[1]);
            for r in prim.corner_radii {
                h = fnv1a_u32(h, u32::from(r));
            }
            h = fnv1a_u32(h, u32::from(prim.border_width));
            h = fnv1a_u32(h, u32::from(prim.shadow_blur));
            h = fnv1a_u32(h, prim.fill_token_or_uv);
            h = fnv1a_u32(h, prim.border_token_or_tex);
            h = fnv1a_u32(h, prim.prim_type_and_flags);
            h = fnv1a_u32(h, prim.z_and_opacity);
            h = fnv1a_u32(
                h,
                prim.transform_idx & unbound_gpu::data::TRANSFORM_ANIMATED_BIT,
            );
            let t_idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
            let resolved_t = transforms
                .get(t_idx)
                .copied()
                .unwrap_or(GpuTransform::IDENTITY);
            h = hash_transform(h, &resolved_t);
            if prim.clip_idx != unbound_gpu::data::CLIP_NONE
                && let Some(c) = clips.get(prim.clip_idx as usize)
            {
                h = fnv1a_u32(h, 1);
                h = hash_clip(h, c);
            } else {
                h = fnv1a_u32(h, 0);
            }
            if prim.extra_payload_idx > 0
                && let Some(p) = payloads.get(prim.extra_payload_idx as usize)
            {
                h = fnv1a_u32(h, 1);
                h = hash_payload(h, p);
            } else {
                h = fnv1a_u32(h, 0);
            }
            h
        }

        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let [rx, ry, rw, rh] = target.roi_logical;
        let rx2 = rx + rw;
        let ry2 = ry + rh;

        // 0. 合并可选显式 content_revision 与逻辑 ROI 量化尺寸（分屏拖拽改变子面板宽高时必改指纹）。
        let (roi_w_bucket, roi_h_bucket) = viewport_to_bucket([rw, rh]);
        h = fnv1a_u32(h, roi_w_bucket);
        h = fnv1a_u32(h, roi_h_bucket);
        if let Some(explicit_rev) = target.content_revision {
            h = fnv1a_u32(h, 0xE1);
            h = fnv1a_u64(h, explicit_rev);
        }

        let prims = &self.collector.primitives;
        let transforms = &self.collector.transforms;
        let clips = &self.collector.clips;
        let payloads = &self.collector.payloads;
        let canvas_count = (self.collector.canvas_primitive_count as usize).min(prims.len());

        // 1. CanvasPass 内容图元及画布相机：仅当图元逻辑包围盒（及裁剪框）与目标 ROI 相交时参与哈希，
        //    避免相邻分屏面板画布渲染误触发当前静态面板重捕。
        let mut matched_canvas = 0u64;
        if canvas_count > 0 {
            let canvas_cam = self.resolved_canvas_gpu_camera();
            let half_w = self.full_viewport.x * 0.5;
            let half_h = self.full_viewport.y * 0.5;
            for prim in &prims[..canvas_count] {
                let x0 = prim.local_pos[0];
                let y0 = prim.local_pos[1];
                let x1 = x0 + prim.size[0];
                let y1 = y0 + prim.size[1];
                let t_idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
                let (mut min_x, mut min_y, mut max_x, mut max_y) = match transforms.get(t_idx) {
                    Some(t) if !t.is_identity() => {
                        let m = t.to_affine();
                        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                        let mut lo_x = f32::INFINITY;
                        let mut lo_y = f32::INFINITY;
                        let mut hi_x = f32::NEG_INFINITY;
                        let mut hi_y = f32::NEG_INFINITY;
                        for (cx, cy) in corners {
                            let tx = m.m00 * cx + m.m01 * cy + m.tx;
                            let ty = m.m10 * cx + m.m11 * cy + m.ty;
                            lo_x = lo_x.min(tx);
                            lo_y = lo_y.min(ty);
                            hi_x = hi_x.max(tx);
                            hi_y = hi_y.max(ty);
                        }
                        (lo_x, lo_y, hi_x, hi_y)
                    }
                    _ => (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)),
                };
                let (pad_scale, clip_offset_x, clip_offset_y) = if let Some(cam) = canvas_cam {
                    let zoom = cam.zoom.max(1e-6);
                    let chunk_bx = (prim.chunk_id[0] - cam.chunk[0]) as f32 * 4096.0 - cam.local[0];
                    let chunk_by = (prim.chunk_id[1] - cam.chunk[1]) as f32 * 4096.0 - cam.local[1];
                    min_x = (chunk_bx + min_x) * zoom + half_w;
                    min_y = (chunk_by + min_y) * zoom + half_h;
                    max_x = (chunk_bx + max_x) * zoom + half_w;
                    max_y = (chunk_by + max_y) * zoom + half_h;
                    (zoom, chunk_bx, chunk_by)
                } else {
                    let bx = prim.chunk_id[0] as f32 * 4096.0;
                    let by = prim.chunk_id[1] as f32 * 4096.0;
                    min_x += bx;
                    min_y += by;
                    max_x += bx;
                    max_y += by;
                    (1.0, bx, by)
                };
                if prim.clip_idx != unbound_gpu::data::CLIP_NONE
                    && let Some(clip) = clips.get(prim.clip_idx as usize)
                {
                    let (cmin_x, cmin_y, cmax_x, cmax_y) = if canvas_cam.is_some() {
                        (
                            (clip_offset_x + clip.aabb_clip[0]) * pad_scale + half_w,
                            (clip_offset_y + clip.aabb_clip[1]) * pad_scale + half_h,
                            (clip_offset_x + clip.aabb_clip[2]) * pad_scale + half_w,
                            (clip_offset_y + clip.aabb_clip[3]) * pad_scale + half_h,
                        )
                    } else {
                        (
                            clip_offset_x + clip.aabb_clip[0],
                            clip_offset_y + clip.aabb_clip[1],
                            clip_offset_x + clip.aabb_clip[2],
                            clip_offset_y + clip.aabb_clip[3],
                        )
                    };
                    min_x = min_x.max(cmin_x);
                    min_y = min_y.max(cmin_y);
                    max_x = max_x.min(cmax_x);
                    max_y = max_y.min(cmax_y);
                    if max_x <= min_x || max_y <= min_y {
                        continue;
                    }
                }
                let pad = if prim.shadow_blur != 0 {
                    64.0 * pad_scale
                } else if prim.border_width != 0 {
                    8.0 * pad_scale
                } else {
                    0.0
                };
                if max_x + pad <= rx
                    || min_x - pad >= rx2
                    || max_y + pad <= ry
                    || min_y - pad >= ry2
                {
                    continue;
                }
                matched_canvas = matched_canvas.wrapping_add(1);
                h = hash_primitive_resolved(h, prim, transforms, clips, payloads);
            }
            if matched_canvas > 0
                && let Some(cam) = canvas_cam
            {
                h = fnv1a_u32(h, cam.chunk[0] as u32);
                h = fnv1a_u32(h, cam.chunk[1] as u32);
                h = fnv1a_f32(h, cam.local[0]);
                h = fnv1a_f32(h, cam.local[1]);
                h = fnv1a_f32(h, cam.zoom);
            }
        }
        h = fnv1a_u64(h, matched_canvas);

        // 2. UiPass 内容层图元：严格筛选 z < max_z_cutoff 且与 ROI 相交。
        let mut matched_ui = 0u64;
        for prim in &prims[canvas_count..] {
            let z = (prim.z_and_opacity >> 16) as u16;
            if target.max_z_cutoff.is_some_and(|cutoff| z >= cutoff) {
                continue;
            }
            let x0 = prim.chunk_id[0] as f32 * 4096.0 + prim.local_pos[0];
            let y0 = prim.chunk_id[1] as f32 * 4096.0 + prim.local_pos[1];
            let x1 = x0 + prim.size[0];
            let y1 = y0 + prim.size[1];
            let t_idx = (prim.transform_idx & unbound_gpu::data::TRANSFORM_INDEX_MASK) as usize;
            let (min_x, min_y, max_x, max_y) = match transforms.get(t_idx) {
                Some(t) if !t.is_identity() => {
                    let m = t.to_affine();
                    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
                    let mut lo_x = f32::INFINITY;
                    let mut lo_y = f32::INFINITY;
                    let mut hi_x = f32::NEG_INFINITY;
                    let mut hi_y = f32::NEG_INFINITY;
                    for (cx, cy) in corners {
                        let tx = m.m00 * cx + m.m01 * cy + m.tx;
                        let ty = m.m10 * cx + m.m11 * cy + m.ty;
                        lo_x = lo_x.min(tx);
                        lo_y = lo_y.min(ty);
                        hi_x = hi_x.max(tx);
                        hi_y = hi_y.max(ty);
                    }
                    (lo_x, lo_y, hi_x, hi_y)
                }
                _ => (x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)),
            };
            let pad = if prim.shadow_blur != 0 {
                64.0
            } else if prim.border_width != 0 {
                8.0
            } else {
                0.0
            };
            if max_x + pad <= rx || min_x - pad >= rx2 || max_y + pad <= ry || min_y - pad >= ry2 {
                continue;
            }
            matched_ui = matched_ui.wrapping_add(1);
            h = hash_primitive_resolved(h, prim, transforms, clips, payloads);
        }
        h = fnv1a_u64(h, matched_ui);

        // 3. 内容层毛玻璃背板（严格排除 z >= cutoff 的浮层背板）。
        let mut matched_backdrops = 0u64;
        for b in &self.backdrops {
            if target.max_z_cutoff.is_some_and(|cutoff| b.z >= cutoff) {
                continue;
            }
            let bx0 = b.rect.origin.x;
            let by0 = b.rect.origin.y;
            let bx1 = bx0 + b.rect.size.x;
            let by1 = by0 + b.rect.size.y;
            if bx1 <= rx || bx0 >= rx2 || by1 <= ry || by0 >= ry2 {
                continue;
            }
            matched_backdrops = matched_backdrops.wrapping_add(1);
            h = fnv1a_u32(h, u32::from(b.z));
            h = fnv1a_f32(h, bx0);
            h = fnv1a_f32(h, by0);
            h = fnv1a_f32(h, b.rect.size.x);
            h = fnv1a_f32(h, b.rect.size.y);
            h = fnv1a_f32(h, b.blur);
            for v in b.corner_radii {
                h = fnv1a_f32(h, v);
            }
            if let Some(tint) = b.tint_color {
                h = fnv1a_u32(h, 1);
                for v in tint {
                    h = fnv1a_f32(h, v);
                }
            } else {
                h = fnv1a_u32(h, 0);
            }
            h = fnv1a_f32(h, b.opacity);
        }
        h = fnv1a_u64(h, matched_backdrops);

        // 4. CustomViewport 内容层与视频帧上传计数。
        let mut matched_viewports = 0u64;
        for entry in &self.custom_viewport_last_entries {
            let vx0 = entry.logical_rect.origin.x;
            let vy0 = entry.logical_rect.origin.y;
            let vx1 = vx0 + entry.logical_rect.size.x;
            let vy1 = vy0 + entry.logical_rect.size.y;
            if vx1 <= rx || vx0 >= rx2 || vy1 <= ry || vy0 >= ry2 {
                continue;
            }
            matched_viewports = matched_viewports.wrapping_add(1);
            h = fnv1a_u64(h, entry.viewport_id.0);
            h = fnv1a_f32(h, vx0);
            h = fnv1a_f32(h, vy0);
            h = fnv1a_f32(h, entry.logical_rect.size.x);
            h = fnv1a_f32(h, entry.logical_rect.size.y);
            if let Some((pw, ph)) = entry.physical_size {
                h = fnv1a_u32(h, pw);
                h = fnv1a_u32(h, ph);
            }
            h = fnv1a_f32(h, entry.render_scale);
        }
        if matched_viewports > 0 {
            h = fnv1a_u64(h, matched_viewports);
            h = fnv1a_u64(h, self.active_preview_custom_viewport_epoch);
        }

        // 全局视频帧上传计数仅在目标处于活跃播放态时合入，避免相邻面板播视频误触发静态面板重捕。
        if target.active_playback {
            let video_metrics = self.asset_hub.video_surface_metrics();
            if video_metrics.active_surfaces > 0 {
                h = fnv1a_u64(h, video_metrics.frame_upload_count);
            }
        }

        h
    }

    /// 在相同帧短路门控之前独立执行快照池退役队列刷新与 `purge_all()` / 预算归零联动（ADR-0133）。
    ///
    /// 即使本帧因 `SceneDiff::Identical` 短路跳过 Swapchain 呈现，空闲窗口调用 `purge_all()`
    /// 或将预算动态归零时也能在 1 帧内将渲染器回收池与持久 `mid_tex` Scratch 显存归零。
    pub fn maintain_snapshot_cache_pool_before_present(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) {
        let Some(pool) = self.snapshot_cache_pool.as_ref().map(|b| b.pool().clone()) else {
            return;
        };
        pool.flush_retired_to_renderer(renderer);

        let vp_logical = [self.full_viewport.x, self.full_viewport.y];
        let vp_bucket = viewport_to_bucket(vp_logical);
        if self
            .snapshot_last_viewport_bucket
            .is_some_and(|prev| prev != vp_bucket)
        {
            let _ = pool.on_viewport_resized(vp_logical);
            renderer.purge_snapshot_recycle_pool();
        }
        self.snapshot_last_viewport_bucket = Some(vp_bucket);

        let dpi_scale = self.ctx.effective_scale();
        let dpi_bucket = dpi_scale_to_bucket(dpi_scale);
        if self
            .snapshot_last_dpi_bucket
            .is_some_and(|prev| prev != dpi_bucket)
        {
            let _ = pool.on_dpi_changed(dpi_scale);
        }
        self.snapshot_last_dpi_bucket = Some(dpi_bucket);

        let purge_epoch = pool.purge_epoch();
        if purge_epoch != self.snapshot_pool_last_observed_purge_epoch {
            self.snapshot_pool_last_observed_purge_epoch = purge_epoch;
            renderer.purge_snapshot_recycle_pool();
            self.active_preview_scheduler.clear_pending_trailing();
            self.snapshot_pool_suppress_auto_capture_this_frame = true;
        }

        let effective_budget = pool.effective_max_bytes();
        if effective_budget == 0 {
            self.snapshot_pool_suppress_auto_capture_this_frame = true;
            if self.snapshot_pool_last_observed_effective_budget != 0
                || renderer.snapshot_recycle_and_scratch_bytes() > 0
            {
                renderer.purge_snapshot_recycle_pool();
            }
        }
        self.snapshot_pool_last_observed_effective_budget = effective_budget;
    }

    /// 判断某快照键提交新纹理后，当前窗口是否需要请求一次纯 `PAINT` 重绘以刷新悬停预览卡片。
    ///
    /// 仅当当前窗口正在悬停该激活页或本窗 `WindowSnapshotPoolBinding` 已绑定该键时返回 `true`；
    /// 该重绘仅触发纹理重绑，不改变内容层指纹，因此不会引起自激重捕循环。
    #[must_use]
    pub fn should_request_redraw_after_snapshot_commit(&self, key: SnapshotCacheKey) -> bool {
        if self
            .active_preview_capture_targets
            .iter()
            .any(|target| target.active_key == key && target.hovering_active_tab)
        {
            return true;
        }
        self.snapshot_cache_pool
            .as_ref()
            .is_some_and(|binding| binding.has_bound_key(key))
    }

    /// 在 GPU `DeviceLost` 发生时通知已挂接的快照池、内置调度器与本窗绑定器清空旧设备纹理并进入恢复期。
    pub(crate) fn on_snapshot_pool_device_lost(&mut self) {
        self.pending_post_frame_roi_capture = None;
        self.completed_post_frame_roi_capture = None;
        self.active_preview_scheduler.reset();
        if let Some(binding) = self.snapshot_cache_pool.as_mut() {
            binding.on_device_lost();
            self.snapshot_pool_last_observed_purge_epoch = binding.pool().purge_epoch();
        }
    }

    /// 在 GPU `DeviceLost` 恢复完成后通知快照池退出恢复期。
    pub(crate) fn on_snapshot_pool_device_recovered(&mut self) {
        if let Some(binding) = self.snapshot_cache_pool.as_ref() {
            binding.pool().on_device_recovered();
        }
    }

    /// 查询指定树形视图中某可见行在最近一次标签塑形时是否发生文本截断（省略或视口裁剪）。
    #[must_use]
    pub fn is_tree_row_label_truncated(&self, tree_key: u64, row_key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<TreeViewScrollSync>(tree_key)
            .is_some_and(|sync| sync.truncated_row_labels.contains(&row_key))
    }

    pub(crate) fn now_ms(&self) -> u64 {
        millis(Duration::from_secs_f64(self.time.max(0.0)))
    }

    /// 获取应用状态。
    #[must_use]
    pub fn state(&self) -> &A::State {
        &self.state
    }

    /// 可变访问应用状态，供需要修改它的外壳使用。
    pub fn state_mut(&mut self) -> &mut A::State {
        &mut self.state
    }

    /// 获取应用实例本身。
    ///
    /// 窗口化外壳需要通过它访问运行时刻意不持有的部分：
    /// 字形缓存、相机以及平台适配器发布的无障碍树。
    ///
    #[must_use]
    pub fn application(&self) -> &A {
        &self.app
    }

    /// 可变访问应用实例。
    pub fn application_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// 同时可变借用应用实例与状态。
    ///
    /// 快照恢复需要成对地拿到两者：分两次借会与借用检查冲突——
    /// 第一个可变借用还活着，第二个就借不出来了。
    pub fn application_and_state_mut(&mut self) -> (&mut A, &mut A::State) {
        (&mut self.app, &mut self.state)
    }

    /// 推进时钟并归约一次 tick。
    ///
    /// 带帧时钟的外壳应调用此方法而非 [`Self::frame`] 的 `dt`，
    /// 使时间驱动型应用仅在真正需要时报告脏帧，而非每次 vsync 都重建。
    ///
    pub fn tick(&mut self, dt: f32) -> DirtyFlags {
        self.tick_with_clock(dt, dt)
    }

    /// 分别按动画步长 `anim_dt` 与真实时钟增量 `clock_dt` 推进运行时（ADR-0035）。
    ///
    /// 宿主从 `WaitUntil` 休眠唤醒后可能经历数百毫秒间隔：动画与弹簧使用钳制后的
    /// `anim_dt` 防数值爆炸，而 `TimerQueue` 与托管工具提示延迟必须按真实流逝时间
    /// `clock_dt` 推进，确保一次性定时器在单次唤醒即精确触发。
    pub fn tick_with_clock(&mut self, anim_dt: f32, clock_dt: f32) -> DirtyFlags {
        let tick_started = Instant::now();
        let anim_dirty = self.advance_with_clock(anim_dt, clock_dt);
        let exploded_tick = self
            .exploded_view
            .tick_with_policy(anim_dt, self.ctx.motion_policy);
        if exploded_tick.changed {
            if exploded_tick.exited {
                self.router.set_exploded_resolver(None);
                self.inspector.devtools_mut().exploded_view_active = false;
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            } else {
                self.sync_exploded_router_resolver();
                self.force_rebuild = true;
                self.dirty |= DirtyFlags::PAINT;
            }
        }
        let timer_dirty = self.poll_timers();
        let mut shortcut_dirty = DirtyFlags::NONE;
        if !self.shortcut_engine.bindings().is_empty() {
            let locked_pt = self
                .locked_pointer_target
                .as_ref()
                .map(|(_, target)| target.clone());
            let ctx_owned = self.collect_shortcut_contexts_with_pointer(locked_pt.as_ref());
            let ctx_refs: Vec<&str> = ctx_owned.iter().map(String::as_str).collect();
            let mut matches = self
                .shortcut_engine
                .process(ShortcutInputEvent::Tick { now: self.time }, &ctx_refs);
            if self.has_active_direct_manipulation_capture() {
                // 直接操纵控件（滑块、进度条、分栏、滚动条、取色器等）持有指针捕获期间，
                // 屏蔽鼠标长按快捷键抢占，防止按住不动时静默丢弃捕获导致滑块/控件状态复原。
                matches.retain(|m| {
                    !(m.phase == TriggerPhase::Hold
                        && matches!(m.chord.key, unbound_input::InputKey::Mouse(_)))
                });
            }
            let mut cancel_dirty = DirtyFlags::NONE;
            if matches.iter().any(|m| {
                m.phase == TriggerPhase::Hold
                    && matches!(m.chord.key, unbound_input::InputKey::Mouse(_))
            }) {
                if let Some(btn) = self.resolve_consumed_mouse_button(&matches) {
                    self.shortcut_consumed_pointer_button = Some(btn);
                }
                let cancelled = self.router.cancel();
                self.sync_router_context();
                if let Some(ev) = cancelled {
                    cancel_dirty = self.reduce_pointer(ev);
                }
            }
            shortcut_dirty = cancel_dirty
                .merge(self.dispatch_shortcut_matches_with_pointer(matches, locked_pt.as_ref()));
        }
        let mut readonly_tick_dirty = DirtyFlags::NONE;
        let dt_ms = (clock_dt.max(0.0) * 1000.0).round() as u32;
        if dt_ms > 0 {
            let copy_feedback_targets: Vec<(u64, u8)> = self
                .mounted_widgets
                .iter()
                .filter_map(|(&k, (_, w))| {
                    let any = w.as_any();
                    if any.is::<unbound_widgets::ReadOnlyInputDesc>() {
                        Some((k, 0))
                    } else if any.is::<unbound_widgets::AlertDesc>()
                        || any.is::<unbound_widgets::ToastEntry>()
                        || any.is::<unbound_widgets::BannerDesc>()
                    {
                        Some((k, 1))
                    } else if any.is::<unbound_widgets::notice::NoticeEntry>()
                        || any.is::<crate::notice_host::ManagedNoticeCardWidget>()
                    {
                        Some((k, 3))
                    } else {
                        None
                    }
                })
                .collect();
            if !copy_feedback_targets.is_empty() {
                let mut store = self.widget_state.borrow_mut();
                for (k, kind) in copy_feedback_targets {
                    let changed = match kind {
                        0 => store
                            .get_mut::<unbound_widgets::ReadOnlyInputState>(k)
                            .is_some_and(|st| st.tick(dt_ms)),
                        1 => store
                            .get_mut::<unbound_widgets::NoticeCopyState>(k)
                            .is_some_and(|st| st.tick(dt_ms)),
                        3 => store
                            .get_mut::<unbound_widgets::notice::NoticeWidgetState>(k)
                            .is_some_and(|st| st.copy_state.tick(dt_ms)),
                        _ => false,
                    };
                    if changed {
                        readonly_tick_dirty = readonly_tick_dirty.merge(DirtyFlags::PAINT);
                    }
                }
            }
        }
        let tick_dirty = self.dispatch(AppEvent::Tick { dt: anim_dt });
        if anim_dt > 0.0 {
            self.last_tick_app_animating = tick_dirty != DirtyFlags::NONE;
        }
        self.last_frame_cpu_timing.tick_ms = tick_started.elapsed().as_secs_f32() * 1000.0;
        anim_dirty
            .merge(timer_dirty)
            .merge(tick_dirty)
            .merge(shortcut_dirty)
            .merge(readonly_tick_dirty)
    }

    /// 获取当前应用上下文。
    #[must_use]
    pub fn context(&self) -> &AppContext {
        &self.ctx
    }

    /// 获取当前帧解析出的指针光标样式。
    #[must_use]
    pub const fn cursor(&self) -> CursorKind {
        self.ctx.cursor
    }

    /// 从当前激活的剪贴板提供者读取文本。
    #[must_use]
    pub fn clipboard_get(&self) -> Option<String> {
        self.ctx.clipboard_get()
    }

    /// 向当前激活的剪贴板提供者写入文本。
    pub fn clipboard_set(&self, text: &str) {
        self.ctx.clipboard_set(text);
    }

    /// 清空当前激活的剪贴板提供者内容。
    pub fn clipboard_clear(&self) {
        self.ctx.clipboard_clear();
    }

    /// 从当前激活的剪贴板提供者读取文本并返回底层错误。
    pub fn try_clipboard_get(&self) -> Result<Option<String>, String> {
        self.ctx.try_clipboard_get()
    }

    /// 向当前激活的剪贴板提供者写入文本并返回底层错误。
    pub fn try_clipboard_set(&self, text: &str) -> Result<(), String> {
        self.ctx.try_clipboard_set(text)
    }

    /// 清空当前激活的剪贴板提供者内容并返回底层错误。
    pub fn try_clipboard_clear(&self) -> Result<(), String> {
        self.ctx.try_clipboard_clear()
    }

    /// 从当前激活的剪贴板提供者读取 RGBA8 图像（`width, height, rgba`）并返回底层错误。
    pub fn try_clipboard_get_image_rgba(&self) -> Result<Option<(u32, u32, Vec<u8>)>, String> {
        self.ctx.try_clipboard_get_image_rgba()
    }

    /// 向当前激活的剪贴板提供者写入 RGBA8 图像并返回底层错误。
    pub fn try_clipboard_set_image_rgba(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<(), String> {
        self.ctx.try_clipboard_set_image_rgba(width, height, rgba)
    }

    /// 按需基于当前帧布局树执行 `unbound-headless` 7 条纯函数几何规则体检（零常态开销）。
    #[must_use]
    pub fn inspect_geometry(&self) -> (unbound_headless::Frame, unbound_headless::Report) {
        let frame = inspector::capture_frame(&self.world, self.ctx.viewport);
        let report = unbound_headless::Harness::run(&frame);
        (frame, report)
    }

    /// 按需扫描当前帧布局树与语义树，返回所有缺失 `A11yNode` 的可见交互/可聚焦节点诊断。
    #[must_use]
    pub fn inspect_a11y_gaps(&self) -> Vec<InspectDiagnostic> {
        inspector::collect_a11y_gap_diagnostics(&self.world, self.semantics())
    }

    /// 按需执行当前帧完整体检（`unbound-headless` 7 条几何规则 + `a11y_missing_semantics` 无障碍语义缺口），
    /// 输出与控制面 `GET /inspect`、`ctl inspect --json` 及 DevTools 布局诊断同构。
    #[must_use]
    pub fn inspect_all_diagnostics(&self) -> Vec<InspectDiagnostic> {
        let (_frame, report) = self.inspect_geometry();
        let mut diagnostics = Self::convert_geometry_diagnostics(&report);
        diagnostics.extend(self.inspect_a11y_gaps());
        diagnostics.sort_by(|a, b| a.rule.cmp(&b.rule).then_with(|| a.node.cmp(&b.node)));
        diagnostics
    }

    /// 将 `unbound-headless` 几何诊断报告转换为统一 [`InspectDiagnostic`] 列表。
    #[must_use]
    pub(crate) fn convert_geometry_diagnostics(
        report: &unbound_headless::Report,
    ) -> Vec<InspectDiagnostic> {
        report
            .diagnostics
            .iter()
            .map(|diag| InspectDiagnostic {
                rule: diag.rule.name().to_owned(),
                node: diag.node,
                source: format!("{}:{}", diag.loc.file, diag.loc.line),
                path: diag.path.clone(),
                rect: [
                    diag.rect.origin.x,
                    diag.rect.origin.y,
                    diag.rect.origin.x + diag.rect.size.x,
                    diag.rect.origin.y + diag.rect.size.y,
                ],
                chain: diag.chain.clone(),
                message: diag.message.clone(),
            })
            .collect()
    }

    /// 可变访问应用上下文。
    ///
    /// 窗口 host 借此在每帧构建视图前同步窗口最大化状态等外部输入。
    pub fn context_mut(&mut self) -> &mut AppContext {
        &mut self.ctx
    }

    /// 返回运行时当前生效的全局 [`unbound_anim::MotionPolicy`]。
    #[must_use]
    pub const fn motion_policy(&self) -> unbound_anim::MotionPolicy {
        self.ctx.motion_policy
    }

    /// 结合系统减弱动画偏好解析 [`unbound_theme::MotionSettings`] 并更新运行时全局动效策略。
    pub fn apply_motion_settings(&mut self, settings: &unbound_theme::MotionSettings) {
        let policy = settings.resolve_policy(unbound_platform::prefers_reduced_motion());
        self.set_motion_policy(policy);
    }

    /// 覆写运行时全局 [`unbound_anim::MotionPolicy`] 并在变化时标记场景重建。
    pub fn set_motion_policy(&mut self, policy: unbound_anim::MotionPolicy) {
        let clamped = unbound_anim::MotionPolicy::with_categories(
            policy.enabled,
            policy.reduced_motion,
            policy.speed_scale,
            policy.categories,
        );
        if self.ctx.motion_policy != clamped {
            self.ctx.motion_policy = clamped;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
        }
    }

    /// 显式覆写运行时减弱动画开关（供无头测试与宿主统一透传）。
    pub fn set_reduced_motion(&mut self, reduced_motion: bool) {
        let mut policy = self.ctx.motion_policy;
        policy.reduced_motion = reduced_motion;
        self.set_motion_policy(policy);
    }

    /// 返回运行时当前生效的全局 [`unbound_theme::LoadingFeedbackPolicy`]。
    #[must_use]
    pub const fn loading_feedback_policy(&self) -> unbound_theme::LoadingFeedbackPolicy {
        self.ctx.loading_feedback_policy
    }

    /// 解析 [`unbound_theme::LoadingFeedbackSettings`] 并更新运行时全局加载延迟策略。
    pub fn apply_loading_feedback_settings(
        &mut self,
        settings: &unbound_theme::LoadingFeedbackSettings,
    ) {
        self.set_loading_feedback_policy(settings.resolve_policy());
    }

    /// 覆写运行时全局 [`unbound_theme::LoadingFeedbackPolicy`] 并在变化时标记场景重建。
    pub fn set_loading_feedback_policy(&mut self, policy: unbound_theme::LoadingFeedbackPolicy) {
        let normalized = policy.normalized();
        if self.ctx.loading_feedback_policy != normalized {
            self.ctx.loading_feedback_policy = normalized;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::PAINT;
        }
    }

    /// 消费 [`AppContext`] 中排队的防误触拖拽守卫配置更新并同步至 [`DragGuardSession`]。
    fn sync_drag_guard_config_from_context(&mut self) {
        if let Some(config) = self.ctx.take_pending_drag_guard_config() {
            self.drag_guard.set_config(config);
        }
    }

    /// 设置指定下拉选择框的展开/收起状态，并标脏触发下一帧浮层重建。
    pub fn set_select_open(&mut self, key: u64, open: bool) {
        self.ctx.set_select_open(key, open);
        self.force_rebuild = true;
        self.dirty |= DirtyFlags::ALL;
    }

    /// 设置当前活跃的 2D 画布世界相机（`None` 清除画布相机）。
    ///
    /// 仅更新相机参数时不会触发场景重建或几何重传，下一帧 GPU 渲染可直接复用持久化图元池。
    pub fn set_canvas_camera(&mut self, camera: Option<CanvasCamera2D>) {
        self.ctx.canvas_camera = camera;
    }

    /// 读取当前活跃的 2D 画布世界相机配置。
    #[must_use]
    pub const fn canvas_camera(&self) -> Option<CanvasCamera2D> {
        self.ctx.canvas_camera
    }

    /// 返回按当前运行时有效缩放比补全 `dpi_scale` 后的活跃画布相机配置。
    #[must_use]
    pub fn active_canvas_camera(&self) -> Option<CanvasCamera2D> {
        self.ctx.canvas_camera.map(|mut cam| {
            if !cam.dpi_scale.is_finite()
                || cam.dpi_scale <= 0.0
                || (cam.dpi_scale - 1.0).abs() < f32::EPSILON
            {
                cam.dpi_scale = self.ctx.effective_scale();
            }
            cam
        })
    }

    /// 返回可直接用于 `PassLayer::Canvas` 渲染通道的 GPU [`unbound_gpu::Camera`]。
    #[must_use]
    pub fn resolved_canvas_gpu_camera(&self) -> Option<unbound_gpu::Camera> {
        self.active_canvas_camera().map(|cam| cam.to_gpu_camera())
    }

    /// 获取最近一帧的场景。
    #[must_use]
    pub fn scene(&self) -> &SceneCollector {
        &self.collector
    }

    /// 返回本帧收集的 64B GPU 双纹理对比差值参数列表（ADR-0144）。
    #[must_use]
    pub fn compare_diff_params(&self) -> &[unbound_gpu::GpuCompareDiffParams] {
        &self.compare_diff_params
    }

    /// 将本帧 64B GPU 双纹理对比差值参数同步至渲染器（空表时显式清空，ADR-0144）。
    pub fn sync_renderer_compare_diff_params(&self, renderer: &mut unbound_gpu::Renderer) {
        crate::sync_scene_compare_diff_params(renderer, &self.compare_diff_params);
    }

    /// 可变访问最近一帧的场景。
    ///
    /// 窗口 host 借此将语义增量排入平台无障碍适配器。
    ///
    pub fn scene_mut(&mut self) -> &mut SceneCollector {
        &mut self.collector
    }

    /// 只读访问最近一帧的语义树。
    ///
    /// 这是 Agent 与屏幕阅读器**共享**的那棵树 —— 不存在第二套供 Agent 自学的
    /// 定制 AST。Agent 侧的一切查询（按角色找控件、按名称定位、读文本与数值）
    /// 都从这里出发。
    ///
    /// 注意：语义树在每帧的布局求解之后才完成层级重建，因此帧内调用应发生在
    /// [`Self::frame`] 返回之后。
    #[must_use]
    pub fn semantics(&self) -> &unbound_a11y::Semantics {
        &self.collector.semantics
    }

    /// 可变访问语义树（用于平台无障碍适配器消费增量更新）。
    #[must_use]
    pub fn semantics_mut(&mut self) -> &mut unbound_a11y::Semantics {
        &mut self.collector.semantics
    }

    /// 取出待推送给平台无障碍栈（Windows UIA / Linux AT-SPI）的 AccessKit 增量更新。
    ///
    /// 若首帧尚未构建根节点，则返回 `None`，避免在辅助技术提前接入时发出缺失根节点的非法快照。
    pub fn take_accessibility_update(&mut self) -> Option<accesskit::TreeUpdate> {
        let root = self.collector.semantics.root();
        self.collector.semantics.get(root)?;
        self.collector.semantics.take_update()
    }

    /// 把本帧声明的语义标注写入语义树。
    ///
    /// 标注在布局求解之后应用，因此控件矩形已是最终值。已有语义节点的控件
    /// 只覆盖显式给出的字段；自绘控件（自身不产出语义节点）则据此新建节点，
    /// 从而与原生控件享有同等的语义地位。
    fn apply_semantic_intents(&mut self) {
        if self.semantic_intents.is_empty() {
            return;
        }
        for (&key, intent) in self.semantic_intents.iter() {
            let Some(node_id) = self.node_keys.get(&key).copied() else {
                continue;
            };
            let rect = self
                .world
                .get(node_id)
                .map(|node| node.world_rect)
                .unwrap_or(Rect::ZERO);
            let existing = self.collector.semantics.get(key).cloned();
            let mut node = existing.unwrap_or_default();
            intent.apply(&mut node);
            if node.role == Role::Unknown {
                // 未指定角色的标注退化为通用容器，而不是「未知」——
                // 后者在读取方眼里等同于没有这个节点。
                node.role = Role::GenericContainer;
            }
            node.bounds = rect;
            self.collector.upsert_semantic(key, node);
        }
    }

    /// 将本帧通过 [`ViewBuilder::register_semantic_region`] 上报的自绘逻辑子区合流写入唯一语义树。
    fn apply_semantic_regions(&mut self) {
        if self.semantic_regions.is_empty() {
            return;
        }
        let sem_root = self.collector.semantics.root();
        for (host_node_id, region) in &self.semantic_regions {
            if region.key == 0 || region.key == sem_root {
                continue;
            }
            let resolved_bounds = match region.space {
                SemanticRegionSpace::Viewport => region.bounds,
                SemanticRegionSpace::ParentLocal => {
                    let origin = host_node_id
                        .and_then(|nid| self.world.get(nid))
                        .map_or(Vec2::ZERO, |n| n.world_rect.origin);
                    Rect::new(
                        origin.x + region.bounds.origin.x,
                        origin.y + region.bounds.origin.y,
                        region.bounds.size.x,
                        region.bounds.size.y,
                    )
                }
            };
            let resolved_parent = match region.parent_key {
                Some(pk)
                    if pk != region.key
                        && (pk == sem_root || self.collector.semantics.get(pk).is_some()) =>
                {
                    pk
                }
                _ => {
                    let mut cursor = *host_node_id;
                    let mut found = sem_root;
                    let mut guard = 0usize;
                    while let Some(nid) = cursor {
                        guard += 1;
                        if guard > unbound_a11y::MAX_TREE_DEPTH {
                            break;
                        }
                        let Some(data) = self.world.get(nid) else {
                            break;
                        };
                        if data.desc.key != 0
                            && data.desc.key != region.key
                            && self.collector.has_semantic_node(data.desc.key)
                        {
                            found = data.desc.key;
                            break;
                        }
                        cursor = self.world.get(data.parent).map(|_| data.parent);
                    }
                    found
                }
            };
            let node = region.to_a11y_node(resolved_bounds);
            self.collector.upsert_semantic(region.key, node);
            self.collector
                .semantics
                .reparent(region.key, resolved_parent);
        }
    }

    /// 获取最近一帧的 diff。
    #[must_use]
    pub fn last_diff(&self) -> &SceneDiff {
        &self.diff
    }

    /// 获取自上一帧以来累积的脏标志。
    #[must_use]
    pub fn dirty(&self) -> DirtyFlags {
        self.dirty
    }

    /// 返回运行时是否仍有待下一帧处理的未消费脏位或强制重建标志。
    ///
    /// 与 `FrameReport::dirty`（代表本帧开头已消费的旧脏位）不同，本方法反映本帧结束后
    /// 仍然挂起、需要继续唤醒下一帧的真实待处理工作。
    #[must_use]
    pub fn has_pending_dirty(&self) -> bool {
        self.dirty.bits() != 0 || self.force_rebuild || self.asset_hub.has_pending_external_redraw()
    }

    /// 将下一帧标记为完整重建。
    pub fn invalidate(&mut self) {
        self.dirty = self.dirty.merge(DirtyFlags::ALL);
        self.force_rebuild = true;
    }

    /// 返回下一帧是否已标记强制全量重建（例如从最小化、遮挡或隐藏态恢复可见后）。
    #[must_use]
    pub const fn needs_full_rebuild(&self) -> bool {
        self.force_rebuild
    }

    /// 仅将下一帧标记为像素重绘，不触发整树布局重建与命中表刷新。
    pub fn invalidate_paint(&mut self) {
        self.dirty = self.dirty.merge(DirtyFlags::PAINT);
        self.only_builtin_anim_dirty = false;
    }

    /// 返回最近一帧自动推导出的物理像素脏区（`None` 表示全帧回退）。
    #[must_use]
    pub const fn last_damage_rect(&self) -> Option<unbound_gpu::damage::DamageRect> {
        self.last_damage_rect
    }

    /// 返回最近一帧实际命中的 CPU 重建路径分级（ADR-0107）。
    #[must_use]
    pub const fn last_cpu_redraw_tier(&self) -> CpuRedrawTier {
        self.last_cpu_redraw_tier
    }

    /// 累计命中 CPU Tier 1（零布局纯重绘）的帧数。
    #[must_use]
    pub const fn tier1_zero_layout_frames(&self) -> u64 {
        self.tier1_zero_layout_frames
    }

    /// 累计命中 CPU Tier 2（跳过 `app.view()` 的内置动画原语直写）的帧数。
    #[must_use]
    pub const fn tier2_direct_patch_frames(&self) -> u64 {
        self.tier2_direct_patch_frames
    }

    /// 累计因图元数/结构变化从 Tier 2 自动回退至 Tier 1 / 全帧的次数。
    #[must_use]
    pub const fn tier2_fallback_count(&self) -> u64 {
        self.tier2_fallback_count
    }

    /// 累计跳过 `HitRouter::set_regions` 重建的帧数。
    #[must_use]
    pub const fn hit_router_skipped_frames(&self) -> u64 {
        self.hit_router_skipped_frames
    }

    /// 返回当前运行时子树记忆化缓存的统计指标（命中、未命中、非纯回退与淘汰计数）。
    #[must_use]
    pub fn memo_stats(&self) -> MemoStats {
        self.memo_cache.stats()
    }

    /// 返回当前运行时是否处于需要实时响应修饰键变化的拖拽或悬停协商态。
    #[must_use]
    pub fn is_drag_or_hover_active(&self) -> bool {
        self.has_active_pointer_interaction()
            || self.outbound_drag_active
            || self.external_drag_hover_active
            || self.drag_arbitrator.active() != unbound_workspace::ActiveDragKind::None
            || self.drag_proxy_content.is_some()
    }

    /// 更新当前键盘修饰键状态并同步至 [`AppContext::modifiers`]；
    /// 当修饰键状态确实发生变化且处于拖拽/悬停态时，主动派发 [`AppEvent::ModifiersChanged`] 并标记 [`DirtyFlags::PAINT`]。
    pub fn set_modifiers(&mut self, modifiers: Modifiers) {
        let _ = self.notify_modifiers_changed(modifiers);
    }

    /// 响应键盘修饰键状态变更：若状态发生变化且处于拖拽/悬停态，则派发 [`AppEvent::ModifiersChanged`] 并标记重绘脏标；
    /// 非拖拽且非悬停场景下仅更新修饰键快照，不触发多余全屏重绘。
    pub fn notify_modifiers_changed(&mut self, modifiers: Modifiers) -> DirtyFlags {
        self.notify_modifiers_changed_with_active_drag(modifiers, false)
    }

    /// 与 [`Self::notify_modifiers_changed`] 相同，允许宿主额外声明跨窗拖拽或 `DragProxy` 正处于活跃态。
    pub fn notify_modifiers_changed_with_active_drag(
        &mut self,
        modifiers: Modifiers,
        host_drag_active: bool,
    ) -> DirtyFlags {
        if self.current_modifiers == modifiers && self.ctx.modifiers == modifiers {
            return DirtyFlags::NONE;
        }
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        if !(host_drag_active || self.is_drag_or_hover_active()) {
            return DirtyFlags::NONE;
        }
        let flags = self
            .dispatch(AppEvent::ModifiersChanged { modifiers })
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    /// 只读查询指定外部 GPU 视口当前已绑定的 Bindless 纹理槽位索引。
    #[must_use]
    pub fn viewport_slot(&self, id: unbound_gpu::ViewportId) -> Option<u32> {
        self.custom_viewport_slots.get(&id).copied()
    }

    /// 回写指定外部 GPU 视口的 GPU Bindless 纹理槽位；槽位变更时仅标记绘制脏标志。
    pub fn commit_viewport_slot(&mut self, id: unbound_gpu::ViewportId, slot: Option<u32>) {
        let prev = self.custom_viewport_slots.get(&id).copied();
        match slot {
            Some(s) => {
                self.custom_viewport_slots.insert(id, s);
                self.ctx.custom_viewport_slots.insert(id, s);
            }
            None => {
                self.custom_viewport_slots.remove(&id);
                self.ctx.custom_viewport_slots.remove(&id);
            }
        }
        if prev != slot {
            self.mark(DirtyFlags::PAINT);
        }
    }

    /// 失效全部已缓存的外部 GPU 视口纹理槽位（供 `DeviceLost` 恢复调用）。
    pub fn invalidate_all_viewport_slots(&mut self) {
        if !self.custom_viewport_slots.is_empty() {
            self.custom_viewport_slots.clear();
            self.ctx.custom_viewport_slots.clear();
            self.mark(DirtyFlags::PAINT);
        } else if !self.ctx.custom_viewport_slots.is_empty() {
            self.ctx.custom_viewport_slots.clear();
        }
    }

    /// 累加窗口运行器上报的自定义 GPU 视口渲染通道派发次数。
    pub fn record_viewport_pass_dispatches(&mut self, count: u32) {
        self.custom_viewport_pending_dispatches = self
            .custom_viewport_pending_dispatches
            .saturating_add(count);
    }

    /// 动态调整指定自定义 GPU 视口的渲染分辨率倍率，不标记布局脏标志，仅在下一帧触发轻量目标同步。
    pub fn set_viewport_render_scale(&mut self, id: unbound_gpu::ViewportId, render_scale: f32) {
        let clamped = unbound_gpu::clamp_render_scale(render_scale);
        let prev = self
            .custom_viewport_render_scale_overrides
            .insert(id, clamped);
        if prev.is_none_or(|old| (old - clamped).abs() > 1e-6) {
            self.custom_viewport_scale_dirty = true;
        }
    }

    /// 在运行期动态注册指定自定义 GPU 视口的 [`unbound_gpu::CustomViewportPass`] 工厂（单窗、多窗与离屏宿主通用，且自动参与 `DeviceLost` 确定性重放）。
    pub fn register_viewport_pass_factory(
        &mut self,
        id: unbound_gpu::ViewportId,
        factory: impl Fn() -> Box<dyn unbound_gpu::CustomViewportPass> + Send + Sync + 'static,
    ) {
        self.pending_viewport_pass_ops
            .push(ViewportPassOp::RegisterFactory {
                id,
                factory: std::sync::Arc::new(factory),
            });
        self.mark(DirtyFlags::PAINT);
    }

    /// 在运行期动态注销指定自定义 GPU 视口的 [`unbound_gpu::CustomViewportPass`]，触发 `on_detach` 并从 `DeviceLost` 重放列表移除。
    pub fn unregister_viewport_pass(&mut self, id: unbound_gpu::ViewportId) {
        self.pending_viewport_pass_ops
            .push(ViewportPassOp::Unregister { id });
        self.mark(DirtyFlags::PAINT);
    }

    /// 排空本帧排队的动态自定义 GPU 视口 Pass 注册与注销操作。
    pub(crate) fn drain_viewport_pass_ops(&mut self) -> Vec<ViewportPassOp> {
        core::mem::take(&mut self.pending_viewport_pass_ops)
    }

    /// 将当前运行时排队的自定义视口 Pass 注册/注销操作应用到离屏 [`unbound_gpu::Renderer`]。
    ///
    /// 返回是否发生了 Bindless 槽位状态变化。
    ///
    /// # Errors
    /// 透传底层 Vulkan Pass 注册或注销错误。
    pub fn apply_pending_viewport_pass_ops(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> Result<bool, unbound_gpu::GpuError> {
        self.collect_custom_viewport_requests();
        let ops = self.drain_viewport_pass_ops();
        let mut slot_changed = false;
        for op in ops {
            match op {
                ViewportPassOp::RegisterFactory { id, factory } => {
                    let pass = factory();
                    let slot = renderer.register_viewport_pass(pass)?;
                    if self.viewport_slot(id) != Some(slot) {
                        slot_changed = true;
                    }
                    self.commit_viewport_slot(id, Some(slot));
                }
                ViewportPassOp::Unregister { id } => {
                    if self.viewport_slot(id).is_some() {
                        slot_changed = true;
                    }
                    self.commit_viewport_slot(id, None);
                    renderer.unregister_viewport_pass(id)?;
                }
            }
        }
        Ok(slot_changed)
    }

    /// 将应用通过 [`AppContext`] 排队的自定义视口渲染倍率覆写与 Pass 生命周期命令同步回运行时。
    fn collect_custom_viewport_requests(&mut self) {
        if !self.ctx.pending_viewport_render_scales.is_empty() {
            let scales = core::mem::take(&mut self.ctx.pending_viewport_render_scales);
            for (id, render_scale) in scales {
                self.set_viewport_render_scale(id, render_scale);
            }
        }
        if !self.ctx.pending_viewport_pass_ops.is_empty() {
            let ops = core::mem::take(&mut self.ctx.pending_viewport_pass_ops);
            self.pending_viewport_pass_ops.extend(ops);
            self.mark(DirtyFlags::PAINT);
        }
    }

    /// 只读借用节点级精确局部悬停状态机。
    #[must_use]
    pub const fn local_hover(&self) -> &LocalHoverState {
        &self.local_hover
    }

    /// 只读访问视口级防震荡避让会话。
    #[must_use]
    pub fn avoidance_session(&self) -> &crate::avoidance_session::AvoidanceSession {
        &self.avoidance_session
    }

    /// 可变访问视口级防震荡避让会话（用于注册跨层 `ExclusionZone` 或标记活跃 `resize` 状态）。
    pub fn avoidance_session_mut(&mut self) -> &mut crate::avoidance_session::AvoidanceSession {
        &mut self.avoidance_session
    }

    /// 导出当前帧指定避让层的只读拖拽硬阻挡快照（聚合 `safe_area`、`ExclusionZone` 与同层 `Fixed` 障碍）。
    #[must_use]
    pub fn drag_barrier_snapshot(
        &self,
        layer: unbound_widgets::avoidance::AvoidanceLayerId,
        exclude_id: Option<u64>,
    ) -> crate::avoidance_session::DragBarrierSnapshot {
        self.avoidance_session
            .drag_barrier_snapshot(layer, exclude_id)
    }

    /// 显式切换视口活跃缩放周期状态（联动 [`AvoidanceSession::set_resizing`]）。
    ///
    /// 退出缩放态时立即标脏布局与绘制，允许先前被锁定的浮层恢复升级与正常材质。
    pub fn set_viewport_resizing(&mut self, resizing: bool) {
        let was_resizing = self.avoidance_session.is_resizing();
        self.avoidance_session.set_resizing(resizing);
        if resizing {
            self.resize_settle_deadline_ms = Some(self.now_ms().saturating_add(180));
        } else {
            self.resize_settle_deadline_ms = None;
            if was_resizing {
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
    }

    /// 查询最近一帧提交至 GPU 管线的去重 `split_z` 分段数（供非重叠同级 Flyout 合批门禁断言）。
    #[must_use]
    pub const fn last_frame_split_z_tiers(&self) -> usize {
        self.last_frame_split_z_tiers
    }

    /// 返回最近一帧被 `LayerTier` 上界防穿透守卫捕获并钳制的越界诊断记录切片（ADR-0060）。
    #[must_use]
    pub fn last_frame_layer_tier_overflows(&self) -> &[LayerTierOverflowRecord] {
        self.collector.layer_tier_overflows()
    }

    /// 结束原生外拖接管标记（供模态守卫 `Drop` 与外拖完成通知复用，确保 panic unwind 也能复位）。
    pub fn finish_outbound_drag_handoff(&mut self) {
        self.outbound_drag_active = false;
    }

    /// 返回当前窗口是否正处于原生外拖接管期间。
    #[must_use]
    pub const fn is_outbound_drag_active(&self) -> bool {
        self.outbound_drag_active
    }

    /// 处理按键按下或释放（非长按重复）。
    pub fn key(&mut self, key: AppKey, pressed: bool, modifiers: Modifiers) -> DirtyFlags {
        self.key_with_repeat(key, pressed, modifiers, false)
    }

    /// 判断命中节点 `node_key` 是否等于 `ancestor_key` 或位于其逻辑子树内。
    fn is_node_within_subtree(&self, node_key: u64, ancestor_key: u64) -> bool {
        if node_key == ancestor_key {
            return true;
        }
        let owner_key = self.hit_owners.get(&node_key).copied();
        if owner_key == Some(ancestor_key) {
            return true;
        }
        let target_node_id = self
            .node_keys
            .get(&ancestor_key)
            .copied()
            .or_else(|| self.world.find_key(ancestor_key));
        let mut curr_id = self
            .node_keys
            .get(&node_key)
            .copied()
            .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
            .or_else(|| self.world.find_key(node_key))
            .or_else(|| owner_key.and_then(|k| self.world.find_key(k)));
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(id) = curr_id else {
                break;
            };
            if target_node_id == Some(id) {
                return true;
            }
            let Some(data) = self.world.get(id) else {
                break;
            };
            if data.desc.key == ancestor_key {
                return true;
            }
            if data.parent == id {
                break;
            }
            curr_id = Some(data.parent);
        }
        false
    }

    /// 处理文本输入。
    pub fn text(&mut self, text: impl Into<String>) -> DirtyFlags {
        let text = text.into();
        if keyboard_dispatch::should_suppress_space_text(self.pressed_key_session, &text) {
            return DirtyFlags::NONE;
        }
        if let Some(flags) = self.handle_devtools_text(&text) {
            return flags;
        }
        let blink_flags = self.reset_caret_blink_on_interaction();
        self.dispatch(AppEvent::Text { text }).merge(blink_flags)
    }

    /// 系统文件悬停在窗口上方（无坐标与默认修饰键的便捷封装）。
    pub fn file_hover(&mut self, paths: Vec<std::path::PathBuf>) -> DirtyFlags {
        self.file_hover_with(paths, None, Modifiers::default())
    }

    /// 系统文件在指定客户区逻辑坐标与修饰键下悬停于窗口上方。
    pub fn file_hover_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.file_hover_with(paths, Some(pos), modifiers)
    }

    /// 系统文件在可选客户区逻辑坐标与修饰键下悬停于窗口上方。
    pub fn file_hover_with(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Option<Vec2>,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        if self.window_content_overlay.blocks_workspace_file_drop() {
            return DirtyFlags::NONE;
        }
        self.external_drag_hover_active = true;
        let _ = self.cancel_active_panel_stack_drag();
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        self.dispatch(AppEvent::FileHover {
            paths,
            pos,
            modifiers,
        })
    }

    /// 系统文件拖放至窗口（无坐标与默认修饰键的便捷封装）。
    pub fn file_drop(&mut self, paths: Vec<std::path::PathBuf>) -> DirtyFlags {
        self.file_drop_with(paths, None, Modifiers::default())
    }

    /// 系统文件在指定客户区逻辑坐标与修饰键下原子批量拖放至窗口。
    pub fn file_drop_at(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Vec2,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.file_drop_with(paths, Some(pos), modifiers)
    }

    /// 系统文件在可选客户区逻辑坐标与修饰键下原子批量拖放至窗口。
    pub fn file_drop_with(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        pos: Option<Vec2>,
        modifiers: Modifiers,
    ) -> DirtyFlags {
        self.external_drag_hover_active = false;
        if self.window_content_overlay.blocks_workspace_file_drop() {
            return DirtyFlags::NONE;
        }
        self.current_modifiers = modifiers;
        self.ctx.modifiers = modifiers;
        self.dispatch(AppEvent::FileDrop {
            paths,
            pos,
            modifiers,
        })
    }

    /// 系统文件悬停已取消。
    pub fn file_hover_cancelled(&mut self) -> DirtyFlags {
        self.external_drag_hover_active = false;
        if self.window_content_overlay.blocks_workspace_file_drop() {
            return DirtyFlags::NONE;
        }
        self.dispatch(AppEvent::FileHoverCancelled)
    }

    /// 返回外部拖拽异步类型探测的非阻塞只读句柄（供宿主或同步协商层经 `try_lock` 消费）。
    #[must_use]
    pub fn external_drag_probe_handle(&self) -> ExternalDragProbeHandle {
        self.external_drag_probe.handle()
    }

    /// 绑定外部拖拽后台异步探测完成后的事件循环唤醒句柄。
    pub fn set_external_drag_wake_handle(&mut self, wake: crate::splash::WakeHandle) {
        self.external_drag_probe.set_wake_handle(wake);
    }

    /// 控制是否启用框架默认自动托管的外部拖入毛玻璃 HUD（默认开启）。
    pub fn set_managed_external_drag_hud_enabled(&mut self, enabled: bool) {
        if self.managed_external_drag_hud_enabled != enabled {
            self.managed_external_drag_hud_enabled = enabled;
            self.mark(DirtyFlags::LAYOUT);
        }
    }

    /// 非阻塞轮询极速 Drop 延迟异步探测校验的完成结果。
    #[must_use]
    pub fn poll_deferred_external_drop_validation(&self) -> Option<DeferredExternalDropValidation> {
        self.external_drag_probe.handle().try_take_completed_drop()
    }

    /// 返回最新一帧收集到的所有可见、可编辑 `PathPicker` 外部拖放目标只读切片。
    #[must_use]
    pub fn path_picker_drop_targets(&self) -> &[PathPickerDropTargetInfo] {
        &self.path_picker_drop_targets
    }

    /// 在最新一帧 `PathPicker` 命中表中查找覆盖 `pos` 且未被顶层模态阻断的最顶层目标。
    #[must_use]
    pub fn hit_test_path_picker_drop_target(&self, pos: Vec2) -> Option<&PathPickerDropTargetInfo> {
        crate::path_picker_drop::hit_test_path_picker_targets(&self.path_picker_drop_targets, pos)
    }

    /// 返回可克隆的跨线程非阻塞 `PathPicker` 命中表只读句柄（供宿主同步协商与模态隔离消费）。
    #[must_use]
    pub fn path_picker_drop_targets_handle(&self) -> PathPickerDropTargetsHandle {
        self.path_picker_drop_targets_handle.clone()
    }

    /// 查看最近一次 `PathPicker` 外部 Drop 路由执行的接受/拒绝回执。
    #[must_use]
    pub fn last_path_picker_drop_outcome(&self) -> Option<&PathPickerDropOutcome> {
        self.last_path_picker_drop_outcome.as_ref()
    }

    /// 取出并清空最近一次 `PathPicker` 外部 Drop 路由执行的接受/拒绝回执。
    #[must_use]
    pub fn take_last_path_picker_drop_outcome(&mut self) -> Option<PathPickerDropOutcome> {
        self.last_path_picker_drop_outcome.take()
    }

    /// 返回最近一次 `InboundDragEvent` 是否已被框架级 `PathPicker` 命中消费（供宿主防穿透与协商）。
    #[must_use]
    pub const fn last_inbound_drag_consumed_by_widget(&self) -> bool {
        self.last_inbound_drag_consumed_by_widget
    }

    /// 返回最近一次数据拖拽（应用内或 OS 外部）是否已被框架内置控件（如 `PathPicker`）消费。
    #[must_use]
    pub const fn last_data_drag_consumed_by_widget(&self) -> bool {
        self.last_inbound_drag_consumed_by_widget
    }

    /// 只读查询指定 `FileDrop` 节点的实时状态（含 `GlobalDragState` 驱动的 `is_standby()` 引导态）。
    #[must_use]
    pub fn file_drop_state(&self, key: u64) -> Option<unbound_widgets::FileDropState> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::FileDropState>(key)
            .cloned()
    }

    /// 读取当前帧只读 [`PathPickerDropTargetSnapshot`]（供 OS `IDropTarget` 同步返回准确 `*pdwEffect`）。
    #[must_use]
    pub fn path_picker_drop_target_snapshot(&self) -> PathPickerDropTargetSnapshot {
        self.path_picker_drop_targets_handle
            .try_snapshot()
            .unwrap_or_else(|| PathPickerDropTargetSnapshot {
                targets: self.path_picker_drop_targets.clone(),
                hovered_target_root: None,
                hovered_drop_effect: None,
                hovered_rejection: None,
                consumed_by_widget: self.last_inbound_drag_consumed_by_widget,
            })
    }

    /// 原子同步运行时内部与 `AppContext` 暴露的最近一次拖拽消费状态（覆盖 OS 外部与应用内拖拽）。
    fn set_last_drag_consumed_by_widget(&mut self, consumed: bool) {
        self.last_inbound_drag_consumed_by_widget = consumed;
        self.ctx.last_drag_consumed_by_widget = consumed;
    }

    /// 立即取消当前外部拖拽会话：复位所有 `PathPicker` 激活/DropZone 态并清理异步探测与挂起投放。
    ///
    /// 用于 `DragLeave`、窗外松手、窗口失焦或键盘 `Esc` 取消拖拽。
    pub fn cancel_external_drag_session(&mut self) -> DirtyFlags {
        let had_active = self.external_drag_hover_active
            || self.managed_external_drag_hud.is_some()
            || self.pending_path_picker_drop.is_some()
            || self.last_inbound_drag_consumed_by_widget
            || self.global_drag_state.is_external_drag();
        self.external_drag_hover_active = false;
        self.managed_external_drag_hud = None;
        self.pending_path_picker_drop = None;
        self.set_last_drag_consumed_by_widget(false);
        self.external_drag_probe.cancel();
        self.path_picker_drop_targets_handle.clear_hover_state();
        if self.global_drag_state.is_external_drag() {
            let _ = self
                .drag_guard
                .cancel_with_arbitrator(&mut self.drag_arbitrator);
            self.clear_global_drag_state_if_active();
        }
        if had_active {
            self.force_rebuild = true;
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    /// 投递外部拖拽事件并同时返回 `(脏标记, consumed_by_widget)`。
    pub fn notify_inbound_drag_event_with_consumption(
        &mut self,
        event: unbound_platform::InboundDragEvent,
    ) -> (DirtyFlags, bool) {
        let flags = self.notify_inbound_drag_event(event);
        (flags, self.last_inbound_drag_consumed_by_widget)
    }

    /// 凭 [`DragGuardSession::evaluate_release`] 签发的 [`DropCommitGrant`] 执行 `PathPicker` 路径回填（ADR-0140 闭环）。
    ///
    /// 校验凭证目标与 `root_key` 一致后，执行路径规范化、写回输入框、触发 `on_change` / `on_commit`
    /// 并记录 [`PathPickerDropOutcome::Accepted`]。
    fn apply_path_picker_drop(
        &mut self,
        grant: &DropCommitGrant,
        root_key: u64,
        input_key: u64,
        path: &std::path::Path,
    ) -> bool {
        if grant.target_id() != DropTargetId::new(root_key) {
            return false;
        }
        self.apply_path_picker_drop_inner(root_key, input_key, path);
        true
    }

    /// 将校验通过的外部 Drop 本地路径规范化并回填至 `PathPicker`，复用既有 `form_binding` 与 `commit` 管道。
    fn apply_path_picker_external_drop(
        &mut self,
        root_key: u64,
        input_key: u64,
        path: &std::path::Path,
    ) {
        self.apply_path_picker_drop_inner(root_key, input_key, path);
    }

    fn apply_path_picker_drop_inner(
        &mut self,
        root_key: u64,
        input_key: u64,
        path: &std::path::Path,
    ) {
        let raw = path.to_string_lossy();
        let final_path = unbound_widgets::normalize_path_input(&raw);
        self.ctx.set_text_input_value(input_key, final_path.clone());
        {
            let mut store = self.widget_state.borrow_mut();
            let runtime_state =
                store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
            runtime_state.last_committed = Some(final_path.clone());
        }
        let _ = self.sync_form_binding(input_key);
        let _ = self.form_bindings.apply_commit(
            input_key,
            &mut *self.state as &mut dyn Any,
            &WidgetValue::Text(final_path.clone()),
        );
        self.last_path_picker_drop_outcome = Some(PathPickerDropOutcome::Accepted {
            root_key,
            path: final_path,
        });
    }

    /// 非阻塞轮询极速 Drop 挂起项：待该世代后台异步探测完成后在主循环校验回填或记录拒绝。
    fn poll_pending_path_picker_drop(&mut self) -> DirtyFlags {
        if self.pending_path_picker_drop.is_none() {
            return DirtyFlags::NONE;
        }
        let Some(completed) = self.external_drag_probe.handle().try_take_completed_drop() else {
            return DirtyFlags::NONE;
        };
        let pending = match self.pending_path_picker_drop.take() {
            Some(p) => p,
            None => return DirtyFlags::NONE,
        };
        if completed.generation_id != pending.generation_id {
            return DirtyFlags::NONE;
        }
        match crate::path_picker_drop::evaluate_path_picker_drop(
            pending.target.mode,
            &pending.target.accept_extensions,
            &pending.payload,
            Some(&completed.snapshot),
            false,
        ) {
            PathPickerDropEvaluation::Accept(path)
            | PathPickerDropEvaluation::OptimisticAccept(path) => {
                self.apply_path_picker_external_drop(
                    pending.target.root_key,
                    pending.target.input_key,
                    &path,
                );
                self.mark(DirtyFlags::ALL);
                DirtyFlags::ALL
            }
            PathPickerDropEvaluation::Reject(reason) => {
                let message = pending
                    .target
                    .labels
                    .format_drop_rejection(pending.target.mode, &reason);
                self.last_path_picker_drop_outcome = Some(PathPickerDropOutcome::Rejected {
                    root_key: pending.target.root_key,
                    reason,
                    message,
                });
                self.mark(DirtyFlags::PAINT);
                DirtyFlags::PAINT
            }
        }
    }

    /// 返回当前托管外部拖入 HUD 所处的渲染载体（窗内 `InWindowOverlay` 或窗外 `GhostDragProxy`）。
    #[must_use]
    pub const fn active_managed_external_drag_hud_carrier(&self) -> Option<DragHudCarrier> {
        self.active_managed_external_drag_hud_carrier
    }

    /// 计算当前活跃的托管外部拖入 HUD 完整规格（合并 0-ms/异步快照、5 语言文案与宿主覆写钩子）。
    pub fn active_managed_external_drag_hud_spec(
        &mut self,
    ) -> Option<(unbound_widgets::DragFeedbackHudSpec, Option<Vec2>)> {
        if !self.managed_external_drag_hud_enabled || !self.drag_arbitrator.allows_file_drop_zone()
        {
            return None;
        }
        let managed = self.managed_external_drag_hud.as_ref()?.clone();
        let probe_snapshot = if !managed.elevated_mode && !managed.payload.files.is_empty() {
            self.external_drag_probe.handle().try_snapshot()
        } else {
            None
        };
        let hint = if managed.elevated_mode {
            unbound_widgets::ExternalDropHint::ElevatedGenericImport
        } else {
            build_external_drop_hint_from_payload(&managed.payload, probe_snapshot.as_ref())
        };
        let hud_ctx = ExternalDragHudContext {
            cursor: managed.cursor,
            payload: &managed.payload,
            hint: &hint,
            effect: managed.effect,
            elevated_mode: managed.elevated_mode,
            probe_snapshot: probe_snapshot.as_ref(),
        };
        let host_override = self.app.override_external_drag_hud(&self.state, &hud_ctx);
        if host_override.suppress_default_hud {
            return None;
        }
        let picker_reject = if host_override.reject_reason.is_none() {
            managed
                .cursor
                .and_then(|pos| self.hit_test_path_picker_drop_target(pos))
                .and_then(|target| {
                    let eval = crate::path_picker_drop::evaluate_path_picker_drop(
                        target.mode,
                        &target.accept_extensions,
                        &managed.payload,
                        probe_snapshot.as_ref(),
                        managed.elevated_mode,
                    );
                    eval.rejection()
                        .map(|reason| target.labels.format_drop_rejection(target.mode, reason))
                })
        } else {
            None
        };
        let effect = host_override.effect.unwrap_or_else(|| {
            if picker_reject.is_some() {
                unbound_workspace::DropEffect::None
            } else {
                managed.effect
            }
        });
        let reject_reason = host_override
            .reject_reason
            .or(picker_reject)
            .or(managed.virtual_files_rejected_reason);
        let spec = unbound_widgets::DragFeedbackHudSpec::InboundExternalDrag {
            hint,
            effect,
            target_label: host_override.target_label,
            reject_reason,
        }
        .with_labels(crate::i18n::drag_hud_labels(self.ctx.locale()));
        Some((spec, managed.cursor))
    }

    /// 将跨程序拖入的单一权威事件（含完整 OS 协议上下文）回灌给应用运行时。
    pub fn notify_inbound_drag_event(
        &mut self,
        event: unbound_platform::InboundDragEvent,
    ) -> DirtyFlags {
        let dropped = event.is_drop();
        let hovering = matches!(event.phase, unbound_platform::InboundDragPhase::Hover);
        if self.window_content_overlay.blocks_workspace_file_drop()
            || !self.drag_arbitrator.allows_file_drop_zone()
        {
            if !hovering || !self.drag_arbitrator.allows_file_drop_zone() {
                self.external_drag_hover_active = false;
                self.managed_external_drag_hud = None;
                self.external_drag_probe.cancel();
                self.set_last_drag_consumed_by_widget(false);
                self.path_picker_drop_targets_handle.clear_hover_state();
            }
            return DirtyFlags::NONE;
        }
        let mods = Modifiers {
            shift: event.modifiers.shift,
            ctrl: event.modifiers.control,
            alt: event.modifiers.alt,
            meta: event.modifiers.meta,
        };
        let cursor_pos = event.pos.map(|(x, y)| Vec2::new(x, y));
        let mut hud_dirty = DirtyFlags::NONE;
        let has_path_pickers =
            !self.registered_path_pickers.is_empty() || !self.path_picker_drop_targets.is_empty();
        match event.phase {
            unbound_platform::InboundDragPhase::Hover => {
                self.pending_path_picker_drop = None;
                let probe_snap = if !event.payload.files.is_empty() {
                    Some(self.external_drag_probe.begin_hover(&event.payload.files))
                } else {
                    self.external_drag_probe.cancel();
                    None
                };
                let hit_picker =
                    cursor_pos.and_then(|pos| self.hit_test_path_picker_drop_target(pos).cloned());
                let hovered_root = hit_picker.as_ref().map(|target| target.root_key);
                if let Some(target) = hit_picker {
                    let eval = crate::path_picker_drop::evaluate_path_picker_drop(
                        target.mode,
                        &target.accept_extensions,
                        &event.payload,
                        probe_snap.as_ref(),
                        false,
                    );
                    self.set_last_drag_consumed_by_widget(true);
                    self.path_picker_drop_targets_handle.update_hover_state(
                        Some(target.root_key),
                        Some(eval.drop_effect()),
                        eval.rejection().cloned(),
                        true,
                    );
                } else {
                    self.set_last_drag_consumed_by_widget(false);
                    self.path_picker_drop_targets_handle
                        .update_hover_state(None, None, None, false);
                }
                let mapped_effect = match event.negotiated_effect {
                    unbound_platform::DropEffect::None => unbound_workspace::DropEffect::None,
                    unbound_platform::DropEffect::Copy => unbound_workspace::DropEffect::Copy,
                    unbound_platform::DropEffect::Move => unbound_workspace::DropEffect::Move,
                    unbound_platform::DropEffect::Link => unbound_workspace::DropEffect::Link,
                };
                self.managed_external_drag_hud =
                    Some(external_drag_probe::ManagedExternalDragHudState {
                        payload: event.payload.clone(),
                        cursor: cursor_pos,
                        effect: mapped_effect,
                        elevated_mode: false,
                        virtual_files_rejected_reason: event.virtual_files_rejected_reason.clone(),
                    });
                let summary = Self::build_external_drag_payload_summary(
                    &event.payload,
                    probe_snap.as_ref(),
                    false,
                );
                if self.update_external_global_drag_state(
                    summary,
                    cursor_pos,
                    mapped_effect,
                    hovered_root,
                ) {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
                if self.managed_external_drag_hud_enabled || has_path_pickers {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
                }
            }
            unbound_platform::InboundDragPhase::Drop => {
                let hit_picker =
                    cursor_pos.and_then(|pos| self.hit_test_path_picker_drop_target(pos).cloned());
                if self.global_drag_state.is_external_drag() {
                    let _ = self
                        .drag_guard
                        .cancel_with_arbitrator(&mut self.drag_arbitrator);
                    if self.clear_global_drag_state_if_active() {
                        hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                if self.managed_external_drag_hud.take().is_some() || has_path_pickers {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
                }
                if let Some(target) = hit_picker {
                    self.external_drag_hover_active = false;
                    self.set_last_drag_consumed_by_widget(true);
                    self.path_picker_drop_targets_handle
                        .update_hover_state(None, None, None, true);
                    self.current_modifiers = mods;
                    self.ctx.modifiers = mods;
                    if event.payload.files.len() == 1 {
                        if let Some(done_snap) =
                            self.external_drag_probe.on_drop(&event.payload.files)
                        {
                            match crate::path_picker_drop::evaluate_path_picker_drop(
                                target.mode,
                                &target.accept_extensions,
                                &event.payload,
                                Some(&done_snap),
                                false,
                            ) {
                                PathPickerDropEvaluation::Accept(path)
                                | PathPickerDropEvaluation::OptimisticAccept(path) => {
                                    self.apply_path_picker_external_drop(
                                        target.root_key,
                                        target.input_key,
                                        &path,
                                    );
                                }
                                PathPickerDropEvaluation::Reject(reason) => {
                                    let message =
                                        target.labels.format_drop_rejection(target.mode, &reason);
                                    self.last_path_picker_drop_outcome =
                                        Some(PathPickerDropOutcome::Rejected {
                                            root_key: target.root_key,
                                            reason,
                                            message,
                                        });
                                }
                            }
                        } else {
                            // 极速 Drop：主线程严禁同步读盘，挂起待后台异步探测完成后在主循环校验回填。
                            let generation_id =
                                self.external_drag_probe.handle().active_generation();
                            self.pending_path_picker_drop =
                                Some(crate::path_picker_drop::PendingPathPickerDrop {
                                    target,
                                    generation_id,
                                    payload: event.payload.clone(),
                                });
                        }
                    } else {
                        self.external_drag_probe.cancel();
                        let eval = crate::path_picker_drop::evaluate_path_picker_drop(
                            target.mode,
                            &target.accept_extensions,
                            &event.payload,
                            None,
                            false,
                        );
                        if let Some(reason) = eval.rejection().cloned() {
                            let message = target.labels.format_drop_rejection(target.mode, &reason);
                            self.last_path_picker_drop_outcome =
                                Some(PathPickerDropOutcome::Rejected {
                                    root_key: target.root_key,
                                    reason,
                                    message,
                                });
                        }
                    }
                    let flags = DirtyFlags::ALL | hud_dirty;
                    self.mark(flags);
                    return flags;
                }
                self.set_last_drag_consumed_by_widget(false);
                self.path_picker_drop_targets_handle.clear_hover_state();
                if !event.payload.files.is_empty() {
                    let _ = self.external_drag_probe.on_drop(&event.payload.files);
                }
            }
            unbound_platform::InboundDragPhase::Leave => {
                let cancel_flags = self.cancel_external_drag_session();
                if cancel_flags != DirtyFlags::NONE || has_path_pickers {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
        }
        self.external_drag_hover_active = hovering;
        self.current_modifiers = mods;
        self.ctx.modifiers = mods;
        let flags = self.dispatch(AppEvent::InboundDragPayload {
            payload: event.payload,
            dropped,
            phase: event.phase,
            pos: cursor_pos,
            modifiers: mods,
            allowed_effects: event.allowed_effects,
            preferred_effect: event.preferred_effect,
            is_right_drag: event.is_right_drag,
            negotiated_effect: event.negotiated_effect,
            virtual_file_drop: event.virtual_file_drop,
            virtual_files_rejected_reason: event.virtual_files_rejected_reason,
        }) | hud_dirty;
        self.mark(flags);
        flags
    }

    /// 将跨程序拖入的多形态标准载荷回灌给应用运行时（便捷封装）。
    pub fn notify_inbound_drag_payload(
        &mut self,
        payload: unbound_platform::PlatformDragPayload,
        dropped: bool,
    ) -> DirtyFlags {
        self.notify_inbound_drag_event(unbound_platform::InboundDragEvent {
            phase: if dropped {
                unbound_platform::InboundDragPhase::Drop
            } else {
                unbound_platform::InboundDragPhase::Hover
            },
            payload,
            ..unbound_platform::InboundDragEvent::default()
        })
    }

    /// 将管理员降级模式下 30ms 非侵入式悬停轮询状态回灌给应用运行时。
    pub fn notify_elevated_drag_hover(
        &mut self,
        hovering: bool,
        pos: Option<Vec2>,
        cursor_screen: (i32, i32),
    ) -> DirtyFlags {
        if self.window_content_overlay.blocks_workspace_file_drop()
            || !self.drag_arbitrator.allows_file_drop_zone()
        {
            if !hovering || !self.drag_arbitrator.allows_file_drop_zone() {
                self.external_drag_hover_active = false;
                self.managed_external_drag_hud = None;
            }
            return DirtyFlags::NONE;
        }
        let mut hud_dirty = DirtyFlags::NONE;
        if hovering {
            let hovered_root = pos
                .and_then(|p| self.hit_test_path_picker_drop_target(p))
                .map(|t| t.root_key);
            self.managed_external_drag_hud =
                Some(external_drag_probe::ManagedExternalDragHudState {
                    payload: unbound_platform::PlatformDragPayload::default(),
                    cursor: pos,
                    effect: unbound_workspace::DropEffect::Copy,
                    elevated_mode: true,
                    virtual_files_rejected_reason: None,
                });
            let summary = DragPayloadSummary::new().with_elevated_mode(true);
            if self.update_external_global_drag_state(
                summary,
                pos,
                unbound_workspace::DropEffect::Copy,
                hovered_root,
            ) {
                hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            if self.managed_external_drag_hud_enabled
                || !self.registered_path_pickers.is_empty()
                || !self.path_picker_drop_targets.is_empty()
            {
                hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
            }
        } else {
            if self.global_drag_state.is_external_drag() {
                let _ = self
                    .drag_guard
                    .cancel_with_arbitrator(&mut self.drag_arbitrator);
                if self.clear_global_drag_state_if_active() {
                    hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
            if self.managed_external_drag_hud.take().is_some()
                || !self.registered_path_pickers.is_empty()
                || !self.path_picker_drop_targets.is_empty()
            {
                hud_dirty = hud_dirty.merge(DirtyFlags::LAYOUT);
            }
        }
        self.external_drag_hover_active = hovering;
        let flags = self.dispatch(AppEvent::ElevatedDragHover {
            hovering,
            pos,
            cursor_screen,
        }) | hud_dirty;
        self.mark(flags);
        flags
    }

    /// 在运行时上下文中安装平台剪贴板提供者。
    pub fn set_clipboard(&mut self, provider: Box<dyn ClipboardProvider>) {
        self.ctx.set_clipboard(provider);
    }

    /// 按物理像素视口尺寸与系统 DPI 缩放比同步更新运行时视口（窗口宿主专用）。
    ///
    /// 逻辑视口由 `physical_size / (os_scale * ui_scale)` 推导；当逻辑视口或有效缩放比
    /// 发生变化时立即触发 `AppEvent::Resize` 并标记完整重排，消除缩放与调整窗口大小时的帧间延迟。
    pub fn sync_physical_viewport(&mut self, physical_size: Vec2, os_scale: f32) -> DirtyFlags {
        let phys = Vec2::new(physical_size.x.max(1.0), physical_size.y.max(1.0));
        let valid_os = if os_scale.is_finite() && os_scale > 0.0 {
            os_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let prev_full = self.full_viewport;
        let prev_scale = self.ctx.effective_scale();
        self.ctx.physical_viewport = phys;
        self.ctx.os_scale = valid_os;
        let next_full = self.ctx.sync_viewport_from_physical();
        self.full_viewport = next_full;
        let content_vp = self.devtools_content_viewport();
        self.last_devtools_content_viewport = content_vp;
        self.ctx.viewport = content_vp.size;
        let next_scale = self.ctx.effective_scale();
        if (next_full - prev_full).length() > 0.01 || (next_scale - prev_scale).abs() > 1e-4 {
            self.last_effective_scale = next_scale;
            if self.exploded_view.is_active() {
                self.sync_exploded_router_resolver();
            }
            if self.frame_count > 0 {
                self.begin_viewport_resize();
            }
            self.force_rebuild = true;
            let flags = self
                .dispatch(AppEvent::Resize {
                    size: content_vp.size,
                })
                .merge(DirtyFlags::ALL);
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    /// 切换运行时语言区域并派发 [`AppEvent::LocaleChanged`]，触发完整布局与文本重绘。
    pub fn set_locale(&mut self, locale: impl Into<String>) -> DirtyFlags {
        let tag = locale.into();
        self.ctx.set_locale(tag.clone());
        self.inspector.devtools_mut().locale = unbound_i18n::Locale::from_tag(&tag);
        self.force_rebuild = true;
        let flags = self
            .dispatch(AppEvent::LocaleChanged { locale: tag })
            .merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::TEXT);
        self.mark(flags);
        flags
    }

    /// 响应操作系统区域/日期时间格式变更事件（如 Win32 `WM_SETTINGCHANGE("intl")`），
    /// 重新探测系统格式并在生效指纹变化时触发重绘与 `memo` 自动失效。
    pub fn notify_locale_format_changed(&mut self) -> DirtyFlags {
        if self.ctx.refresh_system_date_time_format() {
            let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT | DirtyFlags::TEXT;
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    /// 应用是否声明跟随操作系统明暗设置。
    #[must_use]
    pub const fn follows_system_theme(&self) -> bool {
        self.ctx.follow_system_theme
    }

    /// 处理主题变更并同步下发至全部存活托管系统托盘实例。
    /// 返回当前激活主题对应的调色板，用于主题感知的应用内亚克力材质解析（ADR-0067）。
    #[must_use]
    pub fn active_palette(&self) -> unbound_theme::Palette {
        unbound_theme::ThemeSet::for_product_with_system_accent(
            self.ctx.preset,
            self.ctx.accent,
            self.ctx.resolved_system_accent(),
        )
        .palette(self.ctx.theme)
        .with_transparent_mica_calibration(self.ctx.backdrop_active)
    }

    pub fn set_theme(&mut self, kind: ThemeKind) -> DirtyFlags {
        self.ctx.theme = kind;
        self.tray_host.borrow().sync_theme(kind);
        let flags = self
            .dispatch(AppEvent::Theme { kind })
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    /// 获取当前文本渲染生效报告只读快照。
    #[must_use]
    pub fn text_render_report(&self) -> unbound_text::TextRenderReport {
        self.glyph_cache.report()
    }

    /// 获取当前生效的文本渲染设置快照。
    #[must_use]
    pub fn text_settings(&self) -> &unbound_text::TextRenderSettings {
        self.glyph_cache.settings()
    }

    /// 运行期应用文本渲染设置，按三档失效策略清空对应缓存并按需重建光栅器。
    pub fn apply_text_settings(
        &mut self,
        settings: &unbound_text::TextRenderSettings,
    ) -> unbound_text::InvalidationTier {
        let tier = self
            .glyph_cache
            .apply_settings(settings, Some(&mut self.text_engine));
        if tier != unbound_text::InvalidationTier::None {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        tier
    }

    /// 处理入站无障碍动作的两级闭环路由：
    ///
    /// - 模态门禁：先经 `InputArbiter::allows_a11y_target` 校验，阻断被模态遮罩隔离的背景动作；
    /// - 第一级（框架内置仲裁与托管派发）：
    ///   - 严守 ADR-0087：`Focus` / `Blur` 仅经由 `FocusManager` 唯一真相源仲裁生效；
    ///   - 命中内置托管控件（按钮、复选框、开关、滑块、文本/密码/搜索/数字输入框、下拉选择、折叠设置卡、滚动区域等）
    ///     或已登记 `bind_action` 的节点时，自动执行点击/切换/设值/步进/展开折叠/滚入视口；
    /// - 第二级（宿主业务透传）：
    ///   - 未命中托管控件或需要应用侧扩展的动作（含 `ShowContextMenu` 与自定义节点）继续派发 `AppEvent::A11y`。
    pub fn a11y(&mut self, target: u64, action: A11yAction, value: Option<String>) -> DirtyFlags {
        let top_modal = self.overlays.top_modal_node();
        let target_in_modal =
            top_modal.is_none_or(|modal_key| self.is_node_descendant_of_overlay(target, modal_key));
        if !crate::input_arbiter::InputArbiter::allows_a11y_target(top_modal, target_in_modal) {
            return DirtyFlags::NONE;
        }
        let target_disabled = self
            .collector
            .semantics
            .get(target)
            .is_some_and(|node| node.disabled);
        let mut focus_dirty = DirtyFlags::NONE;
        match action {
            A11yAction::Focus => {
                if !target_disabled {
                    let fid = FocusId::new(target);
                    let changed = if self.collector.focus_tree().is_focusable(fid) {
                        self.focus
                            .request_focus_in_tree(
                                self.collector.focus_tree(),
                                fid,
                                FocusCause::Programmatic,
                            )
                            .is_some()
                    } else {
                        self.focus.request_focus(fid, FocusCause::Programmatic);
                        self.pending_focus_request = Some((target, FocusCause::Programmatic));
                        true
                    };
                    if changed {
                        self.sync_focus_context();
                        self.request_bring_into_view(target);
                        focus_dirty = focus_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    }
                }
                return self
                    .dispatch(AppEvent::A11y {
                        target,
                        action,
                        value,
                    })
                    .merge(focus_dirty);
            }
            A11yAction::Blur => {
                if let Some(fc) = self.focus.blur() {
                    self.sync_focus_context();
                    focus_dirty = DirtyFlags::PAINT.merge(self.emit_focus_changed(fc));
                }
                return self
                    .dispatch(AppEvent::A11y {
                        target,
                        action,
                        value,
                    })
                    .merge(focus_dirty);
            }
            A11yAction::ScrollIntoView => {
                self.request_bring_into_view(target);
                focus_dirty = focus_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
            A11yAction::Click => {
                if !target_disabled {
                    if let Some(dirty) = self.handle_a11y_click(target) {
                        return dirty;
                    }
                    let click_dirty = self.synthesize_keyboard_click(target);
                    if click_dirty != DirtyFlags::NONE {
                        return focus_dirty.merge(click_dirty);
                    }
                }
            }
            A11yAction::SetValue => {
                if !target_disabled
                    && let Some(ref val) = value
                    && let Some(dirty) = self.handle_a11y_set_value(target, val)
                {
                    return dirty;
                }
            }
            A11yAction::Increment => {
                if !target_disabled && let Some(dirty) = self.handle_a11y_step(target, 1) {
                    return dirty;
                }
            }
            A11yAction::Decrement => {
                if !target_disabled && let Some(dirty) = self.handle_a11y_step(target, -1) {
                    return dirty;
                }
            }
            A11yAction::Expand => {
                if !target_disabled
                    && let Some(dirty) = self.handle_a11y_expand_collapse(target, true)
                {
                    return dirty;
                }
            }
            A11yAction::Collapse => {
                if !target_disabled
                    && let Some(dirty) = self.handle_a11y_expand_collapse(target, false)
                {
                    return dirty;
                }
            }
            _ => {}
        }
        self.dispatch(AppEvent::A11y {
            target,
            action,
            value,
        })
        .merge(focus_dirty)
    }

    /// 计算节点中心逻辑坐标（用于无障碍动作合成 `AppEvent::Click`）。
    fn node_center_logical(&self, key: u64) -> Vec2 {
        if let Some(&node_id) = self.node_keys.get(&key)
            && let Some(node) = self.world.get(node_id)
        {
            let r = node.world_rect;
            return Vec2::new(r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5);
        }
        if let Some(sem) = self.collector.semantics.get(key) {
            let r = sem.bounds;
            return Vec2::new(r.origin.x + r.size.x * 0.5, r.origin.y + r.size.y * 0.5);
        }
        Vec2::ZERO
    }

    /// 第一级无障碍 `SetValue` 自动派发：文本/密码/搜索输入、滑块、数字输入与下拉选择。
    fn handle_a11y_set_value(&mut self, target: u64, value: &str) -> Option<DirtyFlags> {
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        let (_, widget) = self.mounted_widgets.get(&owner_key).cloned()?;
        let any = widget.as_any();

        if any.is::<unbound_widgets::TextInputDesc>() || any.is::<unbound_widgets::TextAreaDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, unbound_widgets::TextEditState::new);
                st.set_text(value);
            }
            let _ = self.sync_form_binding(owner_key);
            let _ = self.commit_text_input(owner_key, true);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if any.is::<unbound_widgets::PasswordBoxDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, unbound_widgets::PasswordBoxState::new);
                st.text = value.to_owned();
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if any.is::<unbound_widgets::SearchBoxDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, unbound_widgets::SearchBoxState::new);
                st.edit.set_text(value);
            }
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SliderDesc>() {
            let parsed = value.trim().parse::<f32>().ok()?;
            if !parsed.is_finite() {
                return None;
            }
            let lo = desc.min.min(desc.max);
            let hi = desc.min.max(desc.max);
            let clamped = parsed.clamp(lo, hi);
            self.widget_state
                .borrow_mut()
                .insert_state(owner_key, clamped);
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::NumberInputDesc>() {
            let parsed = value.trim().parse::<f64>().ok()?;
            if !parsed.is_finite() {
                return None;
            }
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || {
                    unbound_widgets::NumberInputState::new(desc.min.max(0.0).min(desc.max))
                });
                let _ = st.set_value(parsed, desc);
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectDesc>() {
            let trimmed = value.trim();
            let resolved_idx = trimmed
                .parse::<usize>()
                .ok()
                .filter(|&idx| idx < desc.options.len())
                .or_else(|| {
                    desc.options
                        .iter()
                        .position(|opt| opt == trimmed || opt.eq_ignore_ascii_case(trimmed))
                })?;
            if desc.option_disabled(resolved_idx) {
                return None;
            }
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                    open: false,
                    selected: desc.initial_selection,
                    highlighted: desc.initial_selection,
                });
                st.selected = Some(resolved_idx);
                st.highlighted = Some(resolved_idx);
                st.close();
            }
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        None
    }

    /// 第一级无障碍 `Increment` / `Decrement` 自动派发：滑块、数字输入与下拉选择步进。
    fn handle_a11y_step(&mut self, target: u64, direction: i32) -> Option<DirtyFlags> {
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        let (_, widget) = self.mounted_widgets.get(&owner_key).cloned()?;
        let any = widget.as_any();

        if let Some(desc) = any.downcast_ref::<unbound_widgets::SliderDesc>() {
            let lo = desc.min.min(desc.max);
            let hi = desc.min.max(desc.max);
            let step = if desc.step.is_finite() && desc.step > 0.0 {
                desc.step
            } else {
                ((hi - lo) * 0.05).max(0.01)
            };
            let next = {
                let mut store = self.widget_state.borrow_mut();
                let cur = *store.use_state_or_init(owner_key, || desc.value);
                let updated = (cur + step * direction as f32).clamp(lo, hi);
                store.insert_state(owner_key, updated);
                updated
            };
            let _ = next;
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::NumberInputDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || {
                    unbound_widgets::NumberInputState::new(desc.min.max(0.0).min(desc.max))
                });
                let _ = st.step_by(direction, desc);
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectDesc>() {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                    open: false,
                    selected: desc.initial_selection,
                    highlighted: desc.initial_selection,
                });
                st.step(desc, direction > 0);
            }
            let _ = self.sync_form_binding(owner_key);
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        None
    }

    /// 第一级无障碍 `Expand` / `Collapse` 自动派发：`Select` 下拉弹层与 `SettingsExpander` 折叠设置卡。
    fn handle_a11y_expand_collapse(&mut self, target: u64, expand: bool) -> Option<DirtyFlags> {
        let owner_key = self.resolve_mounted_widget_key(target).unwrap_or(target);
        if let Some((_, widget)) = self.mounted_widgets.get(&owner_key).cloned()
            && let Some(desc) = widget
                .as_any()
                .downcast_ref::<unbound_widgets::SelectDesc>()
        {
            {
                let mut store = self.widget_state.borrow_mut();
                let st = store.use_state_or_init(owner_key, || unbound_widgets::SelectState {
                    open: false,
                    selected: desc.initial_selection,
                    highlighted: desc.initial_selection,
                });
                if expand {
                    st.open();
                } else {
                    st.close();
                }
            }
            if !expand {
                let popup_key = select_popup_key(owner_key);
                self.dismissed_select_popups.insert(popup_key);
                self.overlays.unregister_layer_overlay(popup_key);
                self.active_select_popups
                    .retain(|p| p.select_key != owner_key);
                self.sync_overlay_context();
            }
            self.force_rebuild = true;
            self.mark(DirtyFlags::ALL);
            return Some(DirtyFlags::ALL);
        }
        if self.active_settings_expanders.borrow().contains(&target) {
            let currently_expanded = self
                .widget_state
                .borrow()
                .get::<crate::settings::SettingsExpanderAnimState>(target)
                .map(|st| st.target_expanded);
            if currently_expanded == Some(expand) {
                return Some(DirtyFlags::NONE);
            }
            let pos = self.node_center_logical(target);
            let dirty = self.dispatch(AppEvent::Click {
                node: target,
                pos,
                count: 1,
            });
            return Some(dirty.merge(DirtyFlags::PAINT));
        }
        None
    }

    /// 推进时钟但不产生 `Tick` 事件。
    pub fn advance(&mut self, dt: f32) {
        let _ = self.advance_with_clock(dt, dt);
    }

    fn advance_with_clock(&mut self, anim_dt: f32, clock_dt: f32) -> DirtyFlags {
        let mut content_anim_dirty = DirtyFlags::NONE;
        let step = anim_dt.max(0.0);
        let clock_step = clock_dt.max(step);
        self.time += f64::from(clock_step);
        self.ctx.time = self.time;
        if step > 0.0 {
            self.last_tick_keep_animating = false;
            self.pending_avoidance_dt_sec = (self.pending_avoidance_dt_sec + step).min(0.25);
            if self
                .ctx
                .motion_policy
                .effective_enabled(unbound_anim::MotionCategory::Decorative)
            {
                let eff_dt = self
                    .ctx
                    .motion_policy
                    .effective_dt_for(unbound_anim::MotionCategory::Decorative, step);
                if eff_dt > 0.0 {
                    self.shimmer_phase =
                        (self.shimmer_phase + eff_dt / SKELETON_PERIOD).rem_euclid(1.0);
                    self.spinner_phase = (self.spinner_phase
                        + eff_dt * unbound_widgets::spinner::SPINNER_ROTATIONS_PER_SEC)
                        .rem_euclid(1.0);
                }
            }
        }
        if let Some(deadline_ms) = self.resize_settle_deadline_ms
            && self.now_ms() >= deadline_ms
        {
            self.resize_settle_deadline_ms = None;
            if self.avoidance_session.is_resizing() {
                self.avoidance_session.set_resizing(false);
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        if step > 0.0 && self.has_active_avoidance_animations {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if self.ctx.tick_scale_osd(step) {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        if let Some(session) = self.auto_scroll {
            let found = self
                .scroll_areas
                .iter()
                .rev()
                .find(|area| area.id == session.scroll_key)
                .cloned();
            let mut keep_active = false;
            if let Some(area) = found {
                self.scroll_persistence.cancel_on_user_interrupt(area.id);
                let desc = area.to_scroll_view_desc();
                let axes = unbound_widgets::AutoScrollAxes::from_desc(&desc);
                if area.auto_scroll && axes.any() && !self.auto_scroll_disabled.contains(&area.id) {
                    keep_active = true;
                    if let Some(active) = self.auto_scroll.as_mut() {
                        active.axes = axes;
                    }
                    let (vel, dir) = unbound_widgets::compute_auto_scroll_velocity(
                        session.pointer - session.anchor,
                        axes,
                    );
                    if let Some(active) = self.auto_scroll.as_mut() {
                        active.direction = dir;
                    }
                    self.ctx.cursor = auto_scroll_cursor::auto_scroll_cursor_kind(axes, dir);
                    // 对标 Firefox maxTimeDelta，防止卡顿、失焦或断点恢复后单帧瞬移到底。
                    let auto_scroll_dt = clamp_auto_scroll_dt(anim_dt);
                    if vel.length_squared() > 0.0 && auto_scroll_dt > 0.0 {
                        let moved_offset = {
                            let mut store = self.widget_state.borrow_mut();
                            let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                                area.id,
                                unbound_widgets::ScrollState::new,
                            );
                            st.scroll_by_immediate(&desc, vel * auto_scroll_dt)
                                .then(|| st.offset())
                        };
                        if let Some(after) = moved_offset {
                            self.force_rebuild = true;
                            let app_dirty = self.dispatch(AppEvent::ScrollChanged {
                                target: area.id,
                                offset: after,
                            });
                            self.mark((DirtyFlags::LAYOUT | DirtyFlags::PAINT).merge(app_dirty));
                        }
                    }
                }
            }
            if !keep_active {
                self.exit_auto_scroll();
            }
        }
        if let Some(lease) = self.edge_autoscroll {
            if step > 0.0 && lease.axes.any() {
                if let Some(area) = self
                    .scroll_areas
                    .iter()
                    .rev()
                    .find(|a| a.id == lease.scroll_area_id)
                    .cloned()
                {
                    let desc = area.to_scroll_view_desc();
                    let area_axes = unbound_widgets::EdgeScrollAxes::from_desc(&desc);
                    let effective_axes = unbound_widgets::EdgeScrollAxes {
                        horizontal: lease.axes.horizontal && area_axes.horizontal,
                        vertical: lease.axes.vertical && area_axes.vertical,
                    };
                    if effective_axes.any() {
                        let delta = unbound_widgets::compute_edge_autoscroll_2d(
                            lease.viewport,
                            lease.pointer_viewport,
                            effective_axes,
                            &lease.config,
                            step,
                        );
                        if delta.length_squared() > 0.0 {
                            let moved_offset = {
                                let mut store = self.widget_state.borrow_mut();
                                let st = store.use_state_or_init::<unbound_widgets::ScrollState>(
                                    area.id,
                                    unbound_widgets::ScrollState::new,
                                );
                                st.scroll_by_immediate(&desc, delta).then(|| st.offset())
                            };
                            if let Some(after) = moved_offset {
                                self.force_rebuild = true;
                                let app_dirty = self.dispatch(AppEvent::ScrollChanged {
                                    target: area.id,
                                    offset: after,
                                });
                                self.mark(
                                    (DirtyFlags::LAYOUT | DirtyFlags::PAINT).merge(app_dirty),
                                );
                            }
                        }
                    }
                }
            }
        }
        if step > 0.0 && !self.scroll_areas.is_empty() {
            let policy = self.ctx.motion_policy;
            let (anim_moved, scrollbar_changed) = {
                let mut store = self.widget_state.borrow_mut();
                let mut anim_moved = false;
                let mut changed = false;
                for area in &self.scroll_areas {
                    if let Some(st) = store.get_mut::<unbound_widgets::ScrollState>(area.id) {
                        let desc = area.to_scroll_view_desc();
                        if st.is_animating() && st.step_with_policy(&desc, step, policy) {
                            anim_moved = true;
                        }
                        let v_thumb = unbound_widgets::scrollbar_thumb_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Vertical,
                        );
                        let v_track = unbound_widgets::scrollbar_track_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Vertical,
                        );
                        let h_thumb = unbound_widgets::scrollbar_thumb_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Horizontal,
                        );
                        let h_track = unbound_widgets::scrollbar_track_node(
                            area.id,
                            unbound_widgets::ScrollbarAxis::Horizontal,
                        );
                        let hovering = area.viewport.contains_point(self.ctx.pointer)
                            && (self.ctx.hovered == Some(area.id)
                                || self.ctx.hovered == Some(v_thumb)
                                || self.ctx.hovered == Some(v_track)
                                || self.ctx.hovered == Some(h_thumb)
                                || self.ctx.hovered == Some(h_track));
                        if st.tick_scrollbar_with_policy(step, hovering, policy) {
                            changed = true;
                        }
                    }
                }
                (anim_moved, changed)
            };
            if anim_moved {
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            } else if scrollbar_changed {
                // 仅滚动条淡入/淡出透明度变化，标记 `PAINT` 即可进入 `frame()` 刷新图元，
                // 避免设置 `force_rebuild` 破坏增量布局与 `diff_primitives` 切片上传。
                self.mark(DirtyFlags::PAINT);
            }
            if anim_moved || scrollbar_changed {
                self.last_tick_keep_animating = true;
            }
        }
        if step > 0.0 && !self.active_settings_expanders.borrow().is_empty() {
            let policy = self.ctx.motion_policy;
            let keys: Vec<u64> = self.active_settings_expanders.borrow().clone();
            let mut expander_changed = false;
            {
                let mut store = self.widget_state.borrow_mut();
                for key in keys {
                    if let Some(anim) =
                        store.get_mut::<crate::settings::SettingsExpanderAnimState>(key)
                    {
                        if anim.step(step, policy) {
                            expander_changed = true;
                        }
                    }
                }
            }
            if expander_changed {
                self.last_tick_keep_animating = true;
                self.force_rebuild = true;
                self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            }
        }
        if step > 0.0 && !self.active_tick_widgets.is_empty() {
            let policy = self.ctx.motion_policy;
            let mut any_repaint = false;
            let mut any_relayout = false;
            let mut all_repainted_are_tier2 = true;
            let mut next_active = Vec::with_capacity(self.active_tick_widgets.len());
            {
                let mut store = self.widget_state.borrow_mut();
                for &key in &self.active_tick_widgets {
                    if let Some((_, widget)) = self.mounted_widgets.get(&key) {
                        let outcome = widget.tick_erased(key, step, policy, &mut store);
                        if outcome.repaint
                            && !self.retained_anim_slots.iter().any(|slot| slot.key == key)
                        {
                            all_repainted_are_tier2 = false;
                        }
                        any_repaint |= outcome.repaint;
                        any_relayout |= outcome.relayout;
                        if outcome.keep_animating {
                            next_active.push(key);
                        }
                    }
                }
            }
            self.active_tick_widgets = next_active;
            if !self.active_tick_widgets.is_empty() {
                self.last_tick_keep_animating = true;
            }
            if any_relayout {
                let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                self.force_rebuild = true;
                self.mark(flags);
                content_anim_dirty = content_anim_dirty.merge(flags);
            } else if any_repaint {
                let can_keep_tier2 = all_repainted_are_tier2
                    && !self.force_rebuild
                    && !self.retained_anim_slots.is_empty()
                    && (self.dirty == DirtyFlags::NONE
                        || (self.dirty == DirtyFlags::PAINT && self.only_builtin_anim_dirty));
                if can_keep_tier2 {
                    self.dirty = DirtyFlags::PAINT;
                    self.only_builtin_anim_dirty = true;
                } else {
                    self.mark(DirtyFlags::PAINT);
                }
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
        }
        if step > 0.0 && self.animation_demand.borrow().has_continuous() {
            self.mark(DirtyFlags::PAINT);
        }
        if step > 0.0 {
            let policy = self.ctx.motion_policy;
            let (
                content_hosts,
                loading_scopes,
                tabs_keys,
                nav_views,
                collapsible_panes,
                drawers,
                panel_stacks,
                presence_motions,
                dynamic_split_panes,
            ) = {
                let anims = self.active_content_animations.borrow();
                (
                    anims.content_hosts.clone(),
                    anims.loading_scopes.clone(),
                    anims.tabs.clone(),
                    anims.nav_views.clone(),
                    anims.collapsible_panes.clone(),
                    anims.drawers.clone(),
                    anims.panel_stacks.clone(),
                    anims.presence_motions.clone(),
                    anims.dynamic_split_panes.clone(),
                )
            };
            let mut paint_changed = false;
            let mut zero_layout_paint_changed = false;
            let mut layout_changed = false;
            let mut still_continuous = false;
            let mut next_discrete_wake_ms: Option<u32> = None;
            let mut next_content_hosts = Vec::with_capacity(content_hosts.len());
            let mut next_loading_scopes = Vec::with_capacity(loading_scopes.len());
            let mut next_tabs = Vec::with_capacity(tabs_keys.len());
            let mut next_nav_views = Vec::with_capacity(nav_views.len());
            let mut next_collapsible_panes = Vec::with_capacity(collapsible_panes.len());
            let mut next_drawers = Vec::with_capacity(drawers.len());
            let mut next_panel_stacks = Vec::with_capacity(panel_stacks.len());
            let mut next_presence_motions = Vec::with_capacity(presence_motions.len());
            let mut next_dynamic_split_panes = Vec::with_capacity(dynamic_split_panes.len());
            let mut pane_settled_callbacks: Vec<(bool, CollapsiblePaneSettledCallback)> =
                Vec::new();
            if !content_hosts.is_empty()
                || !loading_scopes.is_empty()
                || !tabs_keys.is_empty()
                || !nav_views.is_empty()
                || !collapsible_panes.is_empty()
                || !drawers.is_empty()
                || !panel_stacks.is_empty()
                || !presence_motions.is_empty()
                || !dynamic_split_panes.is_empty()
            {
                let mut store = self.widget_state.borrow_mut();
                for key in content_hosts {
                    if let Some(st) = store.get_mut::<ContentTransitionHostState>(key) {
                        let outcome = st.tick_detailed(step, policy);
                        if outcome.structural_changed {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if outcome.needs_continuous {
                            still_continuous = true;
                        }
                        if let Some(ms) = outcome.next_discrete_wake_ms {
                            next_discrete_wake_ms =
                                Some(next_discrete_wake_ms.map_or(ms, |prev| prev.min(ms)));
                        }
                        if outcome.needs_continuous || outcome.next_discrete_wake_ms.is_some() {
                            next_content_hosts.push(key);
                        }
                    }
                }
                for key in loading_scopes {
                    if let Some(st) = store.get_mut::<LoadingScopeState>(key) {
                        let outcome = st.tick_detailed(step, policy);
                        if outcome.structural_changed {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if outcome.needs_continuous {
                            still_continuous = true;
                        }
                        if let Some(ms) = outcome.next_discrete_wake_ms {
                            next_discrete_wake_ms =
                                Some(next_discrete_wake_ms.map_or(ms, |prev| prev.min(ms)));
                        }
                        if outcome.needs_continuous || outcome.next_discrete_wake_ms.is_some() {
                            next_loading_scopes.push(key);
                        }
                    }
                }
                for key in tabs_keys {
                    if let Some(st) = store.get_mut::<unbound_widgets::TabsState>(key) {
                        let was_anim = st.is_animating();
                        let still_anim = st.advance_with_policy(step, policy);
                        if was_anim || still_anim {
                            paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_tabs.push(key);
                        }
                    }
                }
                for (key, desc) in nav_views {
                    if let Some(st) = store.get_mut::<unbound_widgets::NavigationViewState>(key) {
                        let was_anim = st.is_animating();
                        let still_anim = st.tick_with_policy(step, &desc, policy);
                        if was_anim || still_anim {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_nav_views.push((key, desc));
                        }
                    }
                }
                for key in collapsible_panes {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<CollapsiblePaneRuntimeState>(key) {
                        if is_frozen {
                            let _ = st.snap_to_target();
                            continue;
                        }
                        let outcome = st.step(step, policy);
                        if outcome.needs_layout {
                            layout_changed = true;
                            paint_changed = true;
                        } else if outcome.changed {
                            zero_layout_paint_changed = true;
                        }
                        if outcome.still_animating {
                            still_continuous = true;
                            next_collapsible_panes.push(key);
                        }
                        if let Some((target_open, Some(cb))) = outcome.settled {
                            pane_settled_callbacks.push((target_open, cb));
                        }
                    }
                }
                for key in drawers {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<unbound_widgets::DrawerState>(key) {
                        if is_frozen {
                            st.snap_to(st.target() >= 0.5);
                            continue;
                        }
                        let changed = st.step_with_policy(step, policy);
                        let still_anim = st.is_animating();
                        if changed || still_anim {
                            layout_changed = true;
                            paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_drawers.push(key);
                        }
                    }
                }
                for key in panel_stacks {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<PanelStackRuntimeState>(key) {
                        let items = st.items.clone();
                        let eff_policy = if is_frozen {
                            MotionPolicy::reduced()
                        } else {
                            policy
                        };
                        let outcome = st.state.tick_with_policy(step, eff_policy, &items);
                        if outcome.relayout {
                            layout_changed = true;
                        }
                        if outcome.repaint || outcome.relayout {
                            paint_changed = true;
                        }
                        if !is_frozen && outcome.keep_animating {
                            still_continuous = true;
                            next_panel_stacks.push(key);
                        }
                    }
                }
                for key in presence_motions {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<PresenceRuntimeState>(key) {
                        if is_frozen {
                            let _ = st.snap_to_target();
                            continue;
                        }
                        let outcome =
                            st.step(step, policy, unbound_anim::PresenceSuppressionReason::NONE);
                        if outcome.changed {
                            zero_layout_paint_changed = true;
                        }
                        if outcome.still_animating {
                            still_continuous = true;
                            next_presence_motions.push(key);
                        }
                        if let Some((target_open, Some(cb))) = outcome.settled {
                            pane_settled_callbacks.push((target_open, cb));
                        }
                    }
                }
                for key in dynamic_split_panes {
                    let is_frozen = store.is_key_frozen(key);
                    if let Some(st) = store.get_mut::<DynamicSplitPanesRuntimeState>(key) {
                        if is_frozen {
                            let _ = st.snap_all();
                            continue;
                        }
                        let (changed, still_anim, needs_layout) = st.step(step, policy);
                        if needs_layout {
                            layout_changed = true;
                            paint_changed = true;
                        } else if changed {
                            zero_layout_paint_changed = true;
                        }
                        if still_anim {
                            still_continuous = true;
                            next_dynamic_split_panes.push(key);
                        }
                    }
                }
            }
            for (target_open, cb) in pane_settled_callbacks {
                cb(target_open);
            }
            {
                let mut anims = self.active_content_animations.borrow_mut();
                anims.content_hosts = next_content_hosts;
                anims.loading_scopes = next_loading_scopes;
                anims.tabs = next_tabs;
                anims.nav_views = next_nav_views;
                anims.collapsible_panes = next_collapsible_panes;
                anims.drawers = next_drawers;
                anims.panel_stacks = next_panel_stacks;
                anims.presence_motions = next_presence_motions;
                anims.dynamic_split_panes = next_dynamic_split_panes;
                anims.has_continuous = still_continuous;
                anims.loading_discrete_wake =
                    next_discrete_wake_ms.map(|ms| Duration::from_millis(u64::from(ms.max(1))));
            }
            if still_continuous {
                self.last_tick_keep_animating = true;
            }
            if layout_changed {
                let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                self.force_rebuild = true;
                self.mark(flags);
                content_anim_dirty = content_anim_dirty.merge(flags);
            } else if paint_changed {
                self.force_rebuild = true;
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            } else if zero_layout_paint_changed {
                // 纯视觉过渡帧（Ghost / GPU translate / opacity）严格走 Tier1ZeroLayout：
                // 仅置位 `DirtyFlags::PAINT`，绝不触发 `force_rebuild` 或 Taffy 重排。
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
        }
        if step > 0.0 {
            let lt_step = self.layout_transitions.step(step, self.ctx.motion_policy);
            if lt_step.any_changed || lt_step.active || lt_step.converged_this_frame {
                // FLIP 过渡帧严格走 CPU Tier 1 ZeroLayout：仅标记 `DirtyFlags::PAINT`，
                // 绝不置位 `force_rebuild` 或 `DirtyFlags::LAYOUT`，100% 兼容 `ViewBuilder::memo`。
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
            if self.inspector.enabled() && self.inspector.devtools().has_active_layout_transitions()
            {
                // DevTools 列表 FLIP 活跃期保活重绘（仅标 `DirtyFlags::PAINT`，收敛后自动 0 FPS 停表）。
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
            let om_step = self.overlay_motion.tick(step, self.ctx.motion_policy);
            if om_step.any_changed || om_step.active || om_step.converged_this_frame {
                // 弹层滑出过渡帧严格走 CPU Tier 1 ZeroLayout：仅标记 `DirtyFlags::PAINT`，
                // 绝不置位 `force_rebuild` 或 `DirtyFlags::LAYOUT`，收敛后精确停表。
                self.mark(DirtyFlags::PAINT);
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
            let icon_step = self
                .icon_motions
                .step(step, self.time, self.ctx.motion_policy);
            if icon_step.repaint || icon_step.converged_this_frame {
                // 图标微动效帧严格走 CPU Tier 1 ZeroLayout（Tier A/B）或 Tier 2 DirectPatch（Tier C），
                // 等待期 `PendingDelay`/`PendingDwell` 保持 `repaint == false` 零重绘，
                // 收敛末帧仅标 `DirtyFlags::PAINT` 输出 `transform_idx == 0` 后即刻休眠。
                let all_icon_motions_retained = !self.retained_anim_slots.is_empty()
                    && self.icon_motions.all_step_dirty_owners_in(|owner| {
                        self.retained_anim_slots.iter().any(|s| s.key == owner)
                    });
                let can_keep_tier2 = all_icon_motions_retained
                    && !self.force_rebuild
                    && (self.dirty == DirtyFlags::NONE
                        || (self.dirty == DirtyFlags::PAINT && self.only_builtin_anim_dirty));
                if can_keep_tier2 {
                    self.dirty = DirtyFlags::PAINT;
                    self.only_builtin_anim_dirty = true;
                } else {
                    self.mark(DirtyFlags::PAINT);
                }
                content_anim_dirty = content_anim_dirty.merge(DirtyFlags::PAINT);
            }
        } else {
            self.icon_motions.sync_clock(self.time);
        }
        content_anim_dirty
    }

    /// 返回当前窗口专属物理像素图标图集的可变引用（ADR-0078）。
    pub fn icon_atlas_mut(&mut self) -> &mut unbound_icons::IconAtlas {
        &mut self.icon_atlas
    }

    /// 返回当前窗口图标图集运行期统计快照。
    #[must_use]
    pub fn icon_atlas_stats(&self) -> unbound_icons::IconAtlasStats {
        self.icon_atlas.stats()
    }

    /// 在 GPU 设备丢失重建时清空图标图集缓存。
    pub fn clear_icon_atlas(&mut self) {
        self.icon_atlas.clear();
    }

    /// 清空因无 GPU 消费方逻辑推进暂存的旧图集与纹理 GPU 操作队列。
    ///
    /// 在 `DeviceLost` 设备重建时调用，防止旧设备残留的图集载荷或纹理操作被提交至新设备。
    pub fn clear_deferred_gpu_queues(&mut self) {
        self.deferred_atlas_uploads.clear();
        self.deferred_external_texture_ops.clear();
        self.deferred_managed_external_texture_ops.clear();
        self.deferred_bc7_ops.clear();
        self.deferred_tile_atlas_ops.clear();
    }

    /// 将未被 GPU 消费的图集上传批次重新回灌至暂存队列，确保下次 [`Self::collect_atlas_uploads`] 一并排出。
    pub fn requeue_atlas_uploads(&mut self, uploads: Vec<AtlasUpload>) {
        if !uploads.is_empty() {
            self.deferred_atlas_uploads.extend(uploads);
        }
    }

    /// 返回当前 CPU 侧场景内容的单调递增修订号。
    ///
    /// 渲染宿主可将该修订号与上次成功上传至 GPU 的修订号比对；若控制面 `settle` 或
    /// 逻辑推进在渲染前已消费过 `SceneDiff`，宿主仍能据此强制递增 `scene_generation`
    /// 并上传最新图元/裁剪数据，杜绝离屏或高 DPI `resize` 后的陈旧画布裁切。
    #[must_use]
    pub const fn scene_revision(&self) -> u64 {
        self.scene_revision
    }

    /// 执行无 GPU 消费方的逻辑帧推进（用于控制面 `settle`、虚拟时钟快进、手势分步等）。
    ///
    /// 与直接调用 [`Self::frame`] 不同，本方法会将本帧产生的字形/图标/资产图集上传批次
    /// 及纹理 GPU 操作暂存回运行时，待下一次真正渲染帧统一排空并上传至 GPU，避免离屏或
    /// 无头交互后出现文字缺失或纹理未上传问题。
    pub fn step_logic_frame(&mut self, dt: f32) -> FrameReport {
        let mut report = self.frame(dt);
        if !report.atlas_uploads.is_empty() {
            self.deferred_atlas_uploads
                .append(&mut report.atlas_uploads);
        }
        if !report.external_texture_ops.is_empty() {
            self.deferred_external_texture_ops
                .append(&mut report.external_texture_ops);
        }
        if !report.managed_external_texture_ops.is_empty() {
            self.deferred_managed_external_texture_ops
                .append(&mut report.managed_external_texture_ops);
        }
        if !report.bc7_ops.is_empty() {
            self.deferred_bc7_ops.append(&mut report.bc7_ops);
        }
        if !report.tile_atlas_ops.is_empty() {
            self.deferred_tile_atlas_ops
                .append(&mut report.tile_atlas_ops);
        }
        report
    }

    fn take_external_texture_ops_merged(&mut self) -> Vec<ExternalTextureOp> {
        let mut ops = core::mem::take(&mut self.deferred_external_texture_ops);
        ops.extend(self.asset_hub.take_external_texture_ops());
        ops
    }

    fn take_managed_external_texture_ops_merged(&mut self) -> Vec<ManagedExternalTextureOp> {
        let mut ops = core::mem::take(&mut self.deferred_managed_external_texture_ops);
        ops.extend(self.asset_hub.take_managed_external_texture_ops());
        ops
    }

    fn take_bc7_ops_merged(&mut self) -> Vec<Bc7GpuOp> {
        let mut ops = core::mem::take(&mut self.deferred_bc7_ops);
        ops.extend(self.asset_hub.take_bc7_ops());
        ops
    }

    fn take_tile_atlas_ops_merged(&mut self) -> Vec<TileAtlasOp> {
        let mut ops = core::mem::take(&mut self.deferred_tile_atlas_ops);
        ops.extend(self.asset_hub.take_tile_atlas_ops());
        ops
    }

    /// 从暂存队列、资产中心、字形缓存与图标图集排空全部待上传任务。
    fn collect_atlas_uploads(&mut self) -> Vec<AtlasUpload> {
        let mut uploads = core::mem::take(&mut self.deferred_atlas_uploads);
        uploads.extend(self.asset_hub.take_uploads());
        let glyph_updates = self.glyph_cache.take_updates();
        let uploaded_glyphs = !glyph_updates.is_empty();
        for update in glyph_updates {
            let kind = match update.target {
                unbound_text::AtlasTarget::Coverage => unbound_gpu::atlas::AtlasKind::R8,
                unbound_text::AtlasTarget::Color => unbound_gpu::atlas::AtlasKind::Rgba8,
            };
            uploads.push(AtlasUpload {
                kind,
                layer: update.layer,
                x: update.x,
                y: update.y,
                width: update.width,
                height: update.height,
                data: update.data,
            });
        }
        if self.glyph_cache.note_upload_and_maybe_trim_cpu_raster(
            uploaded_glyphs,
            unbound_text::GlyphCache::DEFAULT_CPU_RASTER_IDLE_TRIM_FRAMES,
        ) {
            let _ = self.text_engine.shrink_cache_idle();
        }
        for upload in self.icon_atlas.take_pending_uploads() {
            let kind = match upload.format {
                unbound_icons::IconAtlasFormat::R8 => unbound_gpu::atlas::AtlasKind::R8,
                unbound_icons::IconAtlasFormat::Rgba8 => unbound_gpu::atlas::AtlasKind::Rgba8,
            };
            uploads.push(AtlasUpload {
                kind,
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        }
        uploads
    }

    /// 将 GPU `AtlasSet` 当前各已分配页的实际尺寸同步给 `IconAtlas`，确保扩容后缓存 UV 对齐。
    pub(crate) fn sync_icon_atlas_page_sizes(&mut self, atlases: &unbound_gpu::atlas::AtlasSet) {
        sync_icon_atlas_page_sizes_from(&mut self.icon_atlas, atlases);
    }

    /// 重建场景、与上一帧做 diff，并更新路由器、焦点顺序与无障碍快照。
    ///
    ///
    /// 无脏标志且未强制重建的帧为空操作，报告 [`SceneDiff::Identical`]——零开销路径。
    ///
    pub fn frame(&mut self, dt: f32) -> FrameReport {
        self.sync_devtools_context_overrides();
        self.frame_count = self.frame_count.wrapping_add(1);
        self.overlays.set_frame_id(self.frame_count);
        self.icon_atlas.begin_frame(self.frame_count);
        self.icon_motions.begin_frame(self.frame_count);
        self.advance(dt);
        if self.global_drag_state.is_in_app_data_drag() {
            let now_ms = self.now_ms();
            let next_phase = self.drag_guard.tick(now_ms);
            if next_phase != self.global_drag_state.guard_phase {
                self.global_drag_state.guard_phase = next_phase;
                self.bump_global_drag_generation();
            }
        }
        // 界面语言切换或用户自定义 CJK 字体变更会改变东亚字体族。
        // 这里在视图构建前同步给文本引擎，并清空字形图集与整帧重排——否则旧字形会留在缓存里。
        let mut fonts_changed = false;
        let effective_cjk = self.ctx.effective_cjk_family().map(str::to_owned);
        if effective_cjk != self.applied_cjk_family {
            self.applied_cjk_family = effective_cjk;
            self.text_engine
                .set_cjk_family(self.applied_cjk_family.as_deref());
            fonts_changed = true;
        }
        // 全局界面字体族或等宽字体族变更时同步写入 fontdb 默认族并清空塑形缓存。
        if self.ctx.ui_font_family != self.applied_ui_font_family
            || self.ctx.mono_font_family != self.applied_mono_font_family
        {
            self.applied_ui_font_family = self.ctx.ui_font_family.clone();
            self.applied_mono_font_family = self.ctx.mono_font_family.clone();
            apply_font_families_to_engine(
                &mut self.text_engine,
                self.applied_ui_font_family.as_deref(),
                self.applied_mono_font_family.as_deref(),
            );
            fonts_changed = true;
        }
        if fonts_changed {
            self.glyph_cache.clear();
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        // 全局文字字号缩放因子变更时强制重排重绘，使文本测量与光栅化同步生效。
        let current_font_scale = self.ctx.font_scale();
        if (current_font_scale - self.applied_font_scale).abs() > 1e-4 {
            self.applied_font_scale = current_font_scale;
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        // 全局表面材质风格、主题或只读系统透明策略变更时强制重建场景，使所有 SurfaceChrome 同步重解析。
        let current_surface_context = self.ctx.surface_context();
        if current_surface_context != self.applied_surface_context {
            self.applied_surface_context = current_surface_context;
            self.snapshot_theme_generation = self.snapshot_theme_generation.wrapping_add(1).max(1);
            if let Some(binding) = self.snapshot_cache_pool.as_ref() {
                let _ = binding
                    .pool()
                    .on_theme_changed(self.snapshot_theme_generation);
            }
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        // 运行期文本渲染设置变更在视图构建前生效，按三档失效粒度处理字形与排版缓存。
        if let Some(settings) = self.ctx.text_settings.take() {
            self.apply_text_settings(&settings);
        }
        // 先归约自上一帧以来到达的异步结果与定时器，
        // 使仅因它们而唤醒的帧仍会执行重建。
        self.poll_async();
        self.poll_timers();
        let _ = self.drain_tray_events();
        self.report_tray_heartbeats();
        // 若事件归约、快捷键、设置页按钮或异步命令修改了 `ui_scale` / `os_scale`，
        // 在本帧视图构建与布局求解前立即同步逻辑视口并强制全量重排。
        let current_scale = self.ctx.effective_scale();
        if (current_scale - self.last_effective_scale).abs() > 1e-4 {
            self.last_effective_scale = current_scale;
            let resized_full = self.ctx.sync_viewport_from_physical();
            self.full_viewport = resized_full;
            let content_vp = self.devtools_content_viewport();
            self.last_devtools_content_viewport = content_vp;
            self.ctx.viewport = content_vp.size;
            let _ = self.dispatch(AppEvent::Resize {
                size: content_vp.size,
            });
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::ALL;
        }
        // 顶层视口切分：停靠 DevTools 开启或变更停靠方向/尺寸时，宿主应用始终在
        // `content_viewport.size` 内自然重排（彻底替代遮挡式 Overlay 与脆弱的 `top_inset`）。
        let _ = self.sync_devtools_content_viewport();
        let devtools_open = self.inspector.enabled();
        let devtools_window_state = if !devtools_open {
            unbound_gpu::DevToolsWindowState::Closed
        } else if self.devtools_wants_undocked_window() {
            unbound_gpu::DevToolsWindowState::Undocked
        } else {
            unbound_gpu::DevToolsWindowState::Docked
        };
        let live_effective_scale = self.ctx.effective_scale();
        unbound_gpu::GpuPhaseBreadcrumb::set_effective_scale(live_effective_scale);
        unbound_gpu::GpuPhaseBreadcrumb::set_devtools_window_state(devtools_window_state);
        crate::crash::GLOBAL_FLIGHT_RECORDER.record_frame_state(
            self.frame_count,
            crate::crash::FlightFramePhase::View,
            self.ctx.os_scale,
            self.ctx.ui_scale,
            live_effective_scale,
            [self.ctx.viewport.x, self.ctx.viewport.y],
            [
                self.ctx.physical_viewport.x.round().max(0.0) as u32,
                self.ctx.physical_viewport.y.round().max(0.0) as u32,
            ],
            devtools_open,
            devtools_window_state,
        );
        crate::crash::GLOBAL_FLIGHT_RECORDER
            .sync_gpu_report(unbound_gpu::DeviceLostReport::capture());
        // 已解码的资产以与归约相同的方式触发失效。
        let asset_dirty = self.asset_hub.poll(&mut self.text_engine);
        if asset_dirty != DirtyFlags::NONE {
            self.only_builtin_anim_dirty = false;
        }
        self.dirty = self.dirty.merge(asset_dirty);
        if self.ctx.take_scale_osd_dirty() {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
        self.collect_custom_viewport_requests();
        let dirty = core::mem::replace(&mut self.dirty, DirtyFlags::NONE);
        if dirty == DirtyFlags::NONE && !self.force_rebuild {
            let video_metrics = self.asset_hub.video_surface_metrics();
            let mut viewport_resize_count = 0u32;
            if self.custom_viewport_scale_dirty {
                self.custom_viewport_scale_dirty = false;
                for entry in &mut self.custom_viewport_last_entries {
                    if let Some(&override_scale) = self
                        .custom_viewport_render_scale_overrides
                        .get(&entry.viewport_id)
                    {
                        let clamped = unbound_gpu::clamp_render_scale(override_scale);
                        entry.render_scale = clamped;
                        let new_phys = unbound_gpu::compute_viewport_physical_extent(
                            entry.logical_rect.size.x,
                            entry.logical_rect.size.y,
                            entry.effective_scale,
                            clamped,
                        );
                        entry.physical_size = new_phys;
                        if let Some(phys) = new_phys {
                            let prev = self
                                .custom_viewport_last_physical
                                .insert(entry.viewport_id, phys);
                            if prev != Some(phys) {
                                viewport_resize_count = viewport_resize_count.saturating_add(1);
                            }
                        }
                    }
                }
            }
            let custom_viewports = self.custom_viewport_last_entries.clone();
            let active_custom_viewports = custom_viewports.len();
            let viewport_pass_dispatches =
                core::mem::take(&mut self.custom_viewport_pending_dispatches);
            if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
                self.active_preview_custom_viewport_epoch =
                    self.active_preview_custom_viewport_epoch.wrapping_add(1);
            }
            if self.asset_hub.finish_bc7_frame_lru() {
                self.dirty = self.dirty.merge(DirtyFlags::PAINT);
                self.only_builtin_anim_dirty = false;
            }
            self.last_damage_rect = Some(unbound_gpu::damage::DamageRect::EMPTY);
            self.last_cpu_redraw_tier = CpuRedrawTier::Skipped;
            return FrameReport {
                diff: SceneDiff::Identical,
                damage_rect: Some(unbound_gpu::damage::DamageRect::EMPTY),
                cpu_redraw_tier: CpuRedrawTier::Skipped,
                dirty,
                primitives: self.collector.primitives.len(),
                bytes: 0,
                aux_changed: false,
                backdrops: self.backdrops.clone(),
                atlas_uploads: self.collect_atlas_uploads(),
                external_texture_ops: self.take_external_texture_ops_merged(),
                managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
                video_surface_ops: Vec::new(),
                texture_blurs: self.last_texture_blurs.clone(),
                video_frame_upload_count: video_metrics.frame_upload_count,
                video_frame_dropped_count: video_metrics.frame_dropped_count,
                active_video_surfaces: video_metrics.active_surfaces,
                video_vram_bytes: video_metrics.vram_bytes,
                video_eviction_count: video_metrics.eviction_count,
                video_upload_tier: video_metrics.upload_tier,
                custom_viewports,
                active_custom_viewports,
                viewport_pass_dispatches,
                viewport_resize_count,
                bc7_active_pages: self.asset_hub.bc7_active_pages(),
                bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
                bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
                bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
                bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
                bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
                bc7_ops: self.take_bc7_ops_merged(),
                tile_atlas_ops: self.take_tile_atlas_ops_merged(),
            };
        }

        // CPU Tier 2 快路径：当本帧仅由内置自驱动画槽位 tick 触发且无任何外部脏标记/覆盖层时，
        // 跳过整棵 `app.view()`、Taffy 布局与 `HitRouter` 重建，直接原地修补活跃动画槽位图元切片。
        let only_builtin_anim = core::mem::replace(&mut self.only_builtin_anim_dirty, false);
        let tier2_eligible = only_builtin_anim
            && dirty == DirtyFlags::PAINT
            && !self.force_rebuild
            && self.layout_initialized
            && !self.retained_anim_slots.is_empty()
            && !self.inspector.enabled()
            && !self.debug_sanitizers
            && !(self.performance.managed_overlay && self.performance.is_overlay_visible())
            && self.last_host_offset == Vec2::ZERO
            && !self.ctx.is_scale_osd_visible()
            && !self.animation_demand.borrow().has_continuous();
        if tier2_eligible {
            if let Some(report) = self.try_tier2_direct_patch_frame(dirty) {
                return report;
            }
            self.tier2_fallback_count = self.tier2_fallback_count.saturating_add(1);
        }

        // 焦点顺序在重建完成后（见下方 `set_order`）统一发布：此处不得提前用上一帧的
        // 顺序表裁剪焦点，否则同一帧内由事件请求聚焦、本帧才挂载的控件（如刚打开的命令
        // 面板搜索框）会因「不在上一帧顺序表里」被立刻清空焦点。`Tab` 事件在帧前归约时
        // 读取的仍是上一帧发布的顺序表，语义不受影响。
        self.sync_focus_context();

        let mut pass_dirty = dirty;
        let mut view_elapsed_ms = 0.0_f32;
        let mut layout_elapsed_ms = 0.0_f32;
        let mut custom_scale_osd_drawn = false;
        let mut frame_topology_changed = false;
        self.memo_cache.begin_frame(self.frame_count);
        for convergence_pass in 0..2u8 {
            let scale_osd_frame_snapshot = self.ctx.scale_osd_frame();
            let view_started = Instant::now();
            self.memo_cache.begin_pass();
            self.scope_shortcut_contexts.clear();
            self.pointer_target_contexts.clear();
            self.asset_hub.begin_bc7_view_pass();
            self.collector.begin_frame(ROOT);
            self.compare_diff_params.clear();
            self.collector
                .set_surface_context(self.ctx.surface_context());
            self.collector
                .set_outline_metrics(self.ctx.outline_metrics());
            self.collector
                .set_focus_visual_policy(self.ctx.focus_visual_policy());
            self.pending.clear();
            self.semantic_intents.clear();
            self.semantic_regions.clear();
            if convergence_pass == 0 {
                self.widget_state.borrow_mut().begin_frame();
            }
            for old_ephemeral in self.ephemeral_nodes.drain(..) {
                if self.world.get(old_ephemeral).is_some() {
                    self.world.remove(old_ephemeral);
                }
            }
            self.seen_keys.clear();
            self.declared_children.clear();
            let root = self.world.root();
            self.world.set_desc(
                root,
                RawNodeDesc::container().size(self.ctx.viewport.x, self.ctx.viewport.y),
            );

            let had_title_bar_binding = !self.title_bar_bindings.is_empty();
            self.title_bar_bindings.clear();
            self.title_bar_binding_seq = 0;
            self.title_bar_slot_shields.clear();
            self.form_bindings.clear();
            self.bound_action_keys.clear();
            self.registered_selects.clear();
            self.pending_resizable_modals.clear();
            let _ = self.poll_pending_path_picker_drop();
            self.registered_path_pickers.clear();
            self.registered_path_pickers_meta.clear();
            self.path_picker_inputs.clear();
            self.managed_path_pickers.clear();
            self.path_picker_descs.clear();
            let blocked_path_picker_roots: Vec<u64> = self
                .path_picker_drop_targets
                .iter()
                .filter(|t| t.blocked_by_modal)
                .map(|t| t.root_key)
                .collect();
            let prev_select_popup_keys: Vec<u64> = self
                .active_select_popups
                .iter()
                .map(|popup| select_popup_key(popup.select_key))
                .collect();
            self.active_select_popups.clear();
            self.dismissed_select_popups.clear();
            let mut hovered_ancestors = [0u64; 8];
            let router_ancestors = self.router.hovered_ancestors();
            let hovered_ancestors_len = router_ancestors.len().min(hovered_ancestors.len());
            hovered_ancestors[..hovered_ancestors_len]
                .copy_from_slice(&router_ancestors[..hovered_ancestors_len]);
            let effective_pressed = self.effective_pressed_node();
            let (pressed_ancestors, pressed_ancestors_len) =
                self.pressed_ancestors_for(effective_pressed);
            let view_ctx = ViewContext {
                viewport: self.ctx.viewport,
                theme: self.ctx.theme,
                motion_policy: self.ctx.motion_policy,
                loading_feedback_policy: self.ctx.loading_feedback_policy,
                theme_transition: self.ctx.theme_transition,
                theme_transition_remaining_secs: self.ctx.theme_transition_remaining_secs,
                hovered: self.router.hover(),
                hovered_ancestors,
                hovered_ancestors_len: hovered_ancestors_len as u8,
                pressed: effective_pressed,
                pressed_ancestors,
                pressed_ancestors_len,
                focused: self.ctx.focused_raw(),
                focus_visible: self.ctx.focus_visual_active && self.ctx.window_focused,
                force: self.force_rebuild,
                window_maximized: self.ctx.window_maximized,
                window_focused: self.ctx.window_focused,
                window_always_on_top: self.ctx.window_always_on_top,
                window_fullscreen: self.ctx.window_fullscreen,
                backdrop_active: self.ctx.backdrop_active,
                active_title_bar_height: self.ctx.active_title_bar_height,
                active_caption_buttons_width: self.ctx.active_caption_buttons_width,
                locale: self.ctx.i18n.borrow().active_locale_enum(),
                direction: self.ctx.i18n.borrow().direction(),
                date_time_format_fingerprint: self.ctx.date_time_format_fingerprint(),
                os_scale: self.ctx.os_scale,
                elapsed_secs: self.time,
                ui_scale: self.ctx.ui_scale,
                effective_scale: self.ctx.effective_scale(),
                scale_osd_remaining: self.ctx.scale_osd_remaining,
                font_scale: self.ctx.font_scale(),
                shimmer_phase: self.shimmer_phase,
                spinner_phase: self.spinner_phase,
                active_drag_kind: self.global_drag_state.kind,
                drag_generation: self.global_drag_state.generation,
            };
            self.glyph_cache.begin_frame(self.frame_count);
            let mut declared_overlays = FxHashSet::default();
            let mut overlay_pending_ranges = Vec::new();
            self.pending_flyout_placements.clear();
            self.pending_frame_exclusion_zones.clear();
            let mut workspace_pending_ranges = Vec::new();
            let prev_window_overlay_key = self.window_content_overlay.begin_frame();
            let event_sender = self.ctx.event_sender();
            if !self.ctx.window_focused || self.has_tooltip_blocking_overlay() {
                let now_ms = self.now_ms();
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
            self.managed_tooltip.registered_anchors.clear();
            let active_managed_tooltip_anchor = self.managed_tooltip.visible_anchor();
            let _ = self.flush_scroll_commands();
            self.active_settings_expanders.borrow_mut().clear();
            self.active_panel_stacks.borrow_mut().clear();
            self.animation_demand.borrow_mut().clear();
            self.active_content_animations.borrow_mut().clear();
            self.last_frame_text_arena.clear();
            let mut view = ViewBuilder {
                collector: &mut self.collector,
                compare_diff_params: &mut self.compare_diff_params,
                ctx: view_ctx,
                world: &mut self.world,
                assets: &mut self.asset_hub,
                parent: root,
                pending: &mut self.pending,
                widget_state: Rc::clone(&self.widget_state),
                scroll_areas: Rc::clone(&self.ctx.scroll_areas),
                active_settings_expanders: Rc::clone(&self.active_settings_expanders),
                active_panel_stacks: Rc::clone(&self.active_panel_stacks),
                animation_demand: Rc::clone(&self.animation_demand),
                active_content_animations: Rc::clone(&self.active_content_animations),
                pointer: self.ctx.pointer,
                i18n: Rc::clone(&self.ctx.i18n),
                node_keys: &mut self.node_keys,
                sub_widget_rects: &self.sub_widget_rects,
                layout_revision: self.layout_revision,
                seen_keys: &mut self.seen_keys,
                declared_children: &mut self.declared_children,
                ephemeral_nodes: &mut self.ephemeral_nodes,
                scope_shortcut_contexts: &mut self.scope_shortcut_contexts,
                pointer_target_contexts: &mut self.pointer_target_contexts,
                title_bar_bindings: &mut self.title_bar_bindings,
                title_bar_binding_seq: &mut self.title_bar_binding_seq,
                title_bar_slot_shields: &mut self.title_bar_slot_shields,
                semantic_intents: &mut self.semantic_intents,
                semantic_regions: &mut self.semantic_regions,
                frame_text_arena: &mut self.last_frame_text_arena,
                event_sender,
                depth: 0,
                z_base: 0,
                key_scope: KeyScope::root(),
                key_scope_stack: Vec::new(),
                root_key_seq: 0,
                form_bindings: &mut self.form_bindings,
                bound_action_keys: &mut self.bound_action_keys,
                registered_selects: &mut self.registered_selects,
                active_select_popups: &mut self.active_select_popups,
                registered_path_pickers: &mut self.registered_path_pickers,
                registered_path_pickers_meta: &mut self.registered_path_pickers_meta,
                path_picker_inputs: &mut self.path_picker_inputs,
                managed_path_pickers: &mut self.managed_path_pickers,
                path_picker_descs: &mut self.path_picker_descs,
                path_completion_cache: &self.path_completion_cache,
                path_picker_persisted_history: &self.path_picker_persisted_history,
                global_drag_state: &self.global_drag_state,
                blocked_path_picker_roots: &blocked_path_picker_roots,
                overlays: &mut self.overlays,
                focus: &mut self.focus,
                declared_overlays: &mut declared_overlays,
                overlay_pending_ranges: &mut overlay_pending_ranges,
                pending_flyout_placements: &mut self.pending_flyout_placements,
                avoidance_exclusion_zones: &mut self.pending_frame_exclusion_zones,
                window_content_overlay: &mut self.window_content_overlay,
                workspace_pending_ranges: &mut workspace_pending_ranges,
                in_tooltip_overlay: false,
                overlay_primary_cta_scope: None,
                in_settings_trailing_slot: false,
                managed_tooltip_anchors: &mut self.managed_tooltip.registered_anchors,
                active_managed_tooltip_anchor,
                text_engine: &mut self.text_engine,
                glyph_cache: &mut self.glyph_cache,
                icon_atlas: &mut self.icon_atlas,
                icon_motions: &mut self.icon_motions,
                atlas_clock: self.frame_count,
                canvas_camera_override: None,
                devtools_top_inset_hint: None,
                extra_atlas_uploads: &mut self.deferred_atlas_uploads,
                memo_cache: &mut self.memo_cache,
                popup_resize_session: &self.popup_resize_session,
                pending_resizable_modals: &mut self.pending_resizable_modals,
                opaque_surface_depth: 0,
                app_ctx: &self.ctx,
                owner_scope_stack: Vec::new(),
                transition_scope: TransitionScopeContext::new(),
            };
            crate::crash::record_breadcrumb(
                self.frame_count,
                "view",
                format!(
                    "viewport={}x{}",
                    self.ctx.viewport.x.max(0.0) as u32,
                    self.ctx.viewport.y.max(0.0) as u32
                ),
            );
            if let Some(proxy_content) = self.drag_proxy_content.clone() {
                Self::emit_drag_proxy_view(&mut view, self.ctx.viewport, proxy_content);
            } else {
                self.app.view(&self.state, &mut view);
            }
            view.render_open_select_popups();
            custom_scale_osd_drawn = if let Some(ref osd_frame) = scale_osd_frame_snapshot {
                self.app.draw_scale_osd(&self.state, osd_frame, &mut view)
            } else {
                false
            };
            let canvas_camera_override = view.canvas_camera_override;
            let devtools_top_inset_hint = view.devtools_top_inset_hint;
            drop(view);
            {
                let mut anims = self.active_content_animations.borrow_mut();
                for key in anims.ready_scroll_keys.drain(..) {
                    self.scroll_persistence.mark_content_ready(&key);
                }
            }
            for prev_key in prev_select_popup_keys {
                let still_open = self
                    .active_select_popups
                    .iter()
                    .any(|popup| select_popup_key(popup.select_key) == prev_key);
                if !still_open {
                    self.overlays.unregister_layer_overlay(prev_key);
                }
            }
            if let Some(binding) = self.primary_title_bar_binding() {
                self.ctx.active_title_bar_height = binding.height;
                self.ctx.active_caption_buttons_width = binding.caption_buttons_width;
            } else if had_title_bar_binding {
                self.ctx.active_title_bar_height = 0.0;
                self.ctx.active_caption_buttons_width = 0.0;
            }
            if let Some(cam_opt) = canvas_camera_override {
                self.ctx.canvas_camera = cam_opt;
            }
            if self.devtools_top_inset_override.is_none() {
                self.inspector.devtools_mut().top_inset = devtools_top_inset_hint.unwrap_or(0.0);
            }
            if let Some(prev_key) = prev_window_overlay_key {
                let still_active = self
                    .window_content_overlay
                    .active()
                    .is_some_and(|active| active.key == prev_key);
                if !still_active {
                    self.overlays.unregister_layer_overlay(prev_key);
                }
            }
            self.finalize_declared_overlays(
                &declared_overlays,
                &overlay_pending_ranges,
                &workspace_pending_ranges,
            );
            // 帧级声明式排除区统一在 `layout_pending` 首趟 Taffy 求解后实时解析并无条件刷新。
            // `seen_keys` 恒为 `node_keys` 键集的子集；稳态帧键数量一致时直接跳过扫描与分配。
            let mut vanished_any = false;
            if self.seen_keys.len() < self.node_keys.len() {
                self.vanished_nodes_scratch.clear();
                self.vanished_nodes_scratch.extend(
                    self.node_keys
                        .iter()
                        .filter(|(k, _)| !self.seen_keys.contains(k))
                        .map(|(&k, &v)| (k, v)),
                );
                for (k, node) in self.vanished_nodes_scratch.drain(..) {
                    self.node_keys.remove(&k);
                    if self.world.get(node).is_some() {
                        self.world.remove(node);
                        vanished_any = true;
                    }
                }
            }
            // 卸载节点自动清除受控表单代际同步基线（不变量 1，ADR-0164）。
            if self.form_bindings.sync_state_count() > 0 {
                let _ = self.form_bindings.retain_mounted_keys(&self.seen_keys);
            }
            let mut reordered_any = false;
            for (parent, desired) in self.declared_children.drain() {
                if self.world.sync_children_order(parent, &desired) {
                    reordered_any = true;
                }
            }
            // 必须在 `layout_pending` 调用 `world.clear_dirty()` 之前捕获本帧拓扑脏位。
            frame_topology_changed |= self.world.topology_dirty() || reordered_any || vanished_any;
            view_elapsed_ms += view_started.elapsed().as_secs_f32() * 1000.0;
            crate::crash::GLOBAL_FLIGHT_RECORDER.set_phase(crate::crash::FlightFramePhase::Layout);
            crate::crash::record_breadcrumb(
                self.frame_count,
                "layout",
                format!("nodes={}", self.world.len()),
            );
            let layout_started = Instant::now();
            self.collector.set_viewport(Rect::new(
                0.0,
                0.0,
                self.ctx.viewport.x,
                self.ctx.viewport.y,
            ));
            self.layout_pending(pass_dirty.contains(DirtyFlags::LAYOUT) || reordered_any);
            // F9 独立性能浮层的 Tooltip 锚点位于宿主视图之外，需在对账前保留登记；`click_through` 或隐藏态立即清空。
            if self.performance.managed_overlay
                && self.performance.is_overlay_visible()
                && !self.performance.click_through
            {
                for &(anchor_key, _, _) in &self.performance.tooltip_anchors {
                    self.managed_tooltip
                        .registered_anchors
                        .insert(anchor_key, unbound_widgets::TOOLTIP_DELAY_MS as u64);
                }
            } else {
                self.performance.tooltip_anchors.clear();
            }
            // 上下文菜单（含级联子菜单）的托管工具提示锚点在 `layout_pending` 阶段登记，因此统一在布局发射后对账。
            self.reconcile_managed_tooltip_after_view();
            // 原生越界弹出窗检测放在 `layout_pending` 之后，确保直接使用本帧单帧自适应测量落位后的精确边界。
            self.sync_native_popups();
            layout_elapsed_ms += layout_started.elapsed().as_secs_f32() * 1000.0;
            let focus_reconciled = self.reconcile_focus_tree();
            if let Some(focused_id) = self.focus.focused() {
                let show_focus_ring = self.focus.focus_visual(focused_id).show_focus_ring;
                let drew_scope = self.collector.apply_self_focusable_scope_adorner_fallback(
                    focused_id,
                    show_focus_ring,
                    4.0,
                );
                if !drew_scope {
                    self.collector.apply_focus_node_adorner_fallback(
                        focused_id,
                        show_focus_ring,
                        4.0,
                    );
                }
            }
            let bring_into_view_moved = self.process_pending_bring_into_view();
            if convergence_pass == 0 {
                let path_picker_repass = self.reconcile_adaptive_path_pickers();
                let panel_stack_repass = self.reconcile_panel_stack_viewports();
                let layout_query = LayoutQuery {
                    mounted_widgets: &self.mounted_widgets,
                    sub_widget_rects: &self.sub_widget_rects,
                    layout_revision: self.layout_revision,
                    node_keys: &self.node_keys,
                    world: &self.world,
                    viewport: self.ctx.viewport,
                    widget_state: &self.widget_state,
                };
                let post_layout_dirty =
                    self.app
                        .on_after_layout(&mut self.state, &layout_query, &mut self.ctx);
                if path_picker_repass || panel_stack_repass || post_layout_dirty != DirtyFlags::NONE
                {
                    pass_dirty = if path_picker_repass || panel_stack_repass {
                        post_layout_dirty.merge(DirtyFlags::ALL)
                    } else {
                        post_layout_dirty
                    };
                    continue;
                }
                if bring_into_view_moved {
                    pass_dirty = DirtyFlags::ALL;
                    continue;
                }
                if focus_reconciled {
                    pass_dirty = DirtyFlags::PAINT;
                    continue;
                }
            }
            break;
        }
        crate::crash::GLOBAL_FLIGHT_RECORDER.set_phase(crate::crash::FlightFramePhase::Paint);
        let _ = self.memo_cache.evict_unseen(self.frame_count);
        let workspace_primitives = self
            .collector
            .primitives
            .iter()
            .filter(|p| {
                unbound_abi::LayerTier::classify(p.depth_u16()) == unbound_abi::LayerTier::Flow
            })
            .count();
        self.window_content_overlay
            .set_last_frame_workspace_primitives(workspace_primitives);
        // 语义标注在布局求解之后应用：控件的最终矩形此时已确定。
        self.apply_semantic_intents();
        // 语义层级仅在拓扑或语义键集变化时重建，使稳态帧跳过 O(N) 遍历。
        let _ = self
            .collector
            .rebuild_semantic_hierarchy_if_needed(&self.world, frame_topology_changed);
        if !custom_scale_osd_drawn && self.ctx.is_scale_osd_visible() {
            let desc = self.ctx.build_scale_osd_desc();
            let pct_text = self.ctx.scale_osd_state().formatted_percentage();
            let scale = self.ctx.effective_scale();
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut self.text_engine,
                cache: &mut self.glyph_cache,
                atlas_clock: self.frame_count,
                raster_scale: scale,
                caret_blink_visible: true,
            };
            let label_glyphs = text_ctx.shape_line(
                &pct_text,
                desc.reset_rect(),
                desc.recommended_font_size(),
                600,
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            );
            let out = unbound_widgets::emit_scale_osd(
                MANAGED_SCALE_OSD_KEY,
                &desc,
                ControlState::default(),
                &label_glyphs,
            );
            push_resolved_widget_output(
                &mut self.collector,
                MANAGED_SCALE_OSD_KEY,
                out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                scale,
                self.ctx.theme == ThemeKind::HighContrast,
            );
        }
        if self.drag_proxy_content.is_none() {
            if let Some((hud_spec, cursor_opt)) = self.active_managed_external_drag_hud_spec() {
                let scale = self.ctx.effective_scale();
                let layout = unbound_widgets::build_drag_hud_layout(&hud_spec);
                let carrier = resolve_drag_hud_carrier(cursor_opt, self.ctx.viewport);
                let prev_carrier = self.active_managed_external_drag_hud_carrier;
                self.active_managed_external_drag_hud_carrier = Some(carrier);

                match carrier {
                    DragHudCarrier::InWindowOverlay => {
                        if prev_carrier == Some(DragHudCarrier::GhostDragProxy) {
                            self.window_commands
                                .push(WindowCommand::CloseDragProxyGhost);
                        }
                        let viewport_rect = Rect::new(
                            0.0,
                            0.0,
                            self.ctx.viewport.x.max(1.0),
                            self.ctx.viewport.y.max(1.0),
                        );
                        let cursor = cursor_opt.unwrap_or_else(|| {
                            Vec2::new(self.ctx.viewport.x * 0.5, self.ctx.viewport.y * 0.5)
                        });
                        let hud_rect = unbound_widgets::position_drag_hud_rect(
                            cursor,
                            layout.preferred_size,
                            &[viewport_rect],
                            unbound_widgets::DRAG_HUD_CURSOR_OFFSET,
                        );
                        let mut text_ctx = unbound_widgets::TextCtx {
                            engine: &mut self.text_engine,
                            cache: &mut self.glyph_cache,
                            atlas_clock: self.frame_count,
                            raster_scale: scale,
                            caret_blink_visible: true,
                        };
                        let out = unbound_widgets::emit_drag_feedback_hud_with_text(
                            &hud_spec,
                            hud_rect,
                            unbound_widgets::DragHudTokens::standard(),
                            &[],
                            &[],
                            Some(&mut text_ctx),
                            unbound_abi::LayerTier::TOP_MOST_BASE.saturating_add(100),
                        );
                        push_resolved_widget_output(
                            &mut self.collector,
                            MANAGED_EXTERNAL_DRAG_HUD_KEY,
                            out,
                            &mut self.icon_atlas,
                            &mut text_ctx,
                            &mut self.icon_motions,
                            self.ctx.motion_policy,
                            scale,
                            self.ctx.theme == ThemeKind::HighContrast,
                        );
                    }
                    DragHudCarrier::GhostDragProxy => {
                        let cursor = cursor_opt.unwrap_or(Vec2::ZERO);
                        let offset = unbound_widgets::DRAG_HUD_CURSOR_OFFSET;
                        let screen_rect = unbound_platform::ScreenRect::new(
                            ((cursor.x + offset.x) * scale).round() as i32,
                            ((cursor.y + offset.y) * scale).round() as i32,
                            (layout.preferred_size.x * scale).round().max(1.0) as u32,
                            (layout.preferred_size.y * scale).round().max(1.0) as u32,
                        );
                        self.window_commands
                            .push(WindowCommand::SyncDragProxyComposite {
                                title: layout.primary_label,
                                screen_rect,
                                visible: true,
                                content: DragProxyContent::hud_only(hud_spec),
                            });
                    }
                }
            } else if self.active_managed_external_drag_hud_carrier.take()
                == Some(DragHudCarrier::GhostDragProxy)
            {
                self.window_commands
                    .push(WindowCommand::CloseDragProxyGhost);
            }
        }
        self.apply_semantic_regions();
        self.sync_a11y_projection();
        // 帧末纪元 GC：精准回收本帧未发射（卸载/离屏）的图标微动效槽位与 LRU 占位。
        self.icon_motions.gc_unseen(self.frame_count);
        // 在所有语义来源（控件、语义标注、ScaleOsd、自绘子区、模态根投影）齐备后清扫本帧消失节点。
        self.collector.end_semantic_frame();
        self.dispatch_lifecycle();

        // 发布新的命中区域与焦点顺序。命中区域归属表与世界树同帧更新，
        // 使合成子命中键（sub_hits）能被映射回逻辑父链参与冒泡。
        let mut regions = core::mem::take(&mut self.collector.regions);
        // 帧尾诊断：检查登记在 `bound_action_keys` 中但本帧零 `HitRegion` 的动作键。
        // 严禁 panic（合法条件渲染、离屏裁剪或显式 `POINTER_THROUGH` 都会出现零命中），
        // 仅记录有序诊断列表并输出 `tracing::warn!`。
        self.unhit_bound_action_keys.clear();
        if !self.bound_action_keys.is_empty() {
            let hit_keys: FxHashSet<u64> = regions.iter().map(|region| region.node).collect();
            for &action_key in &self.bound_action_keys {
                if !hit_keys.contains(&action_key) {
                    self.unhit_bound_action_keys.push(action_key);
                }
            }
            if !self.unhit_bound_action_keys.is_empty() {
                self.unhit_bound_action_keys.sort_unstable();
                tracing::warn!(
                    frame = self.frame_count,
                    count = self.unhit_bound_action_keys.len(),
                    keys = ?self.unhit_bound_action_keys,
                    "bound action key emitted zero HitRegion in this frame; call bind_action before container or check POINTER_THROUGH"
                );
            }
        }
        self.hit_owners.clear();
        for (hit_key, owner_key) in core::mem::take(&mut self.collector.hit_owners) {
            if hit_key != owner_key || !self.hit_owners.contains_key(&hit_key) {
                self.hit_owners.insert(hit_key, owner_key);
            }
        }
        self.overlay_hit_owners.clear();
        for (hit_key, overlay_key) in core::mem::take(&mut self.collector.overlay_hit_owners) {
            self.overlay_hit_owners.insert(hit_key, overlay_key);
        }
        self.collect_path_picker_drop_targets();
        self.sync_performance_commands_from_ctx();
        // 帧末收口多段后景切分上限（ADR-0069 / ADR-0147）：
        // 经过 `LayerAllocator` 的表面由上游单源裁决，严禁在此静默吞掉上游超限；
        // 仅当存在直接绕过 `LayerAllocator` 的底层 `SurfaceChrome` 请求（如 `DeepNestedBackdropsApp`）时，
        // 执行兼容性降级以免破坏既有低层渲染测试。
        let has_unallocated_backdrop = self
            .collector
            .backdrops
            .iter()
            .any(|b| b.z > 0 && !self.pending_backdrop_split_z.contains_key(&b.node));
        if has_unallocated_backdrop {
            let _ = self.collector.enforce_backdrop_tier_budget();
        }
        // 观察者效应硬隔离：在注入 DevTools 高亮、停靠面板与 F9 浮层之前冻结纯宿主场景基线，
        // 确保诊断覆盖层绝不污染宿主图元数、字形数、`DevToolsSnapshot` 与 `FrameCaptureSnapshot`。
        let host_ui_primitive_count = self.collector.primitives.len();
        self.host_backdrop_count = self.collector.backdrops.len();
        let host_glyph_count_usize = self
            .collector
            .primitives
            .iter()
            .chain(self.collector.canvas_primitives.iter())
            .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
            .count();
        self.host_glyph_count = u32::try_from(host_glyph_count_usize).unwrap_or(u32::MAX);
        self.sync_devtools_perf_consumer();
        // 若处于左侧停靠（`content_vp.origin.x > 0.0`），在送入渲染与命中路由前对宿主图元、
        // 裁剪矩形、后景区域与热区矩形统一平移 `+content_vp.origin`，使宿主完整内容自然落在面板右侧。
        let host_content_vp = self.devtools_content_viewport();
        let host_offset = host_content_vp.origin;
        self.last_host_offset = if host_offset.x.abs() > 1e-4 || host_offset.y.abs() > 1e-4 {
            host_offset
        } else {
            Vec2::ZERO
        };
        if host_offset.x.abs() > 1e-4 || host_offset.y.abs() > 1e-4 {
            for prim in &mut self.collector.primitives {
                prim.local_pos[0] += host_offset.x;
                prim.local_pos[1] += host_offset.y;
            }
            for clip in &mut self.collector.clips {
                clip.aabb_clip[0] += host_offset.x;
                clip.aabb_clip[1] += host_offset.y;
                clip.aabb_clip[2] += host_offset.x;
                clip.aabb_clip[3] += host_offset.y;
                if unbound_gpu::is_finite_rounded_clip(clip.rounded_clip_0) {
                    clip.rounded_clip_0[0] += host_offset.x;
                    clip.rounded_clip_0[1] += host_offset.y;
                }
                if unbound_gpu::is_finite_rounded_clip(clip.rounded_clip_1) {
                    clip.rounded_clip_1[0] += host_offset.x;
                    clip.rounded_clip_1[1] += host_offset.y;
                }
            }
            for region in &mut regions {
                region.bounds = region.bounds.translate(host_offset);
                if let Some(clip) = region.clip.as_mut() {
                    clip.rect = clip.rect.translate(host_offset);
                }
            }
            for area in &mut self.scroll_areas {
                area.viewport = area.viewport.translate(host_offset);
            }
            for backdrop in &mut self.collector.backdrops {
                backdrop.rect = backdrop.rect.translate(host_offset);
            }
            for (rect, _) in self.mounted_widgets.values_mut() {
                *rect = rect.translate(host_offset);
            }
            for (rect, _) in self.sub_widget_rects.values_mut() {
                *rect = rect.translate(host_offset);
            }
        }

        // 爆炸视图（Exploded View）3D 层级压实 / 瞬态帧冻结回放 / 原生浮窗 3D 占位注入。
        let exploded_active = self.exploded_view.is_active();
        let mut exploded_layer_table: Vec<u32> = Vec::new();
        let mut exploded_canvas_layers: Vec<u32> = Vec::new();
        let mut exploded_3d_end_before_canvas: usize = 0;
        let exploded_palette = if exploded_active {
            Some(self.active_palette())
        } else {
            None
        };
        if exploded_active {
            self.exploded_view.last_host_content_vp = host_content_vp;
            if self.exploded_view.is_frozen() && self.exploded_view.frozen_frame.is_some() {
                if let Some(frozen) = self.exploded_view.frozen_frame.as_ref() {
                    self.collector.canvas_primitives.clear();
                    self.collector.primitives = frozen.host_primitives.clone();
                    self.collector.payloads = frozen.host_payloads.clone();
                    self.collector.transforms = frozen.host_transforms.clone();
                    self.collector.clips = frozen.host_clips.clone();
                    self.backdrops = frozen.host_backdrops.clone();
                    regions = frozen.host_regions.clone();
                    exploded_layer_table = frozen.layer_table.clone();
                }
            } else {
                let mut compaction = crate::exploded_view::compact_exploded_layers(
                    &self.exploded_raw_prim_tags,
                    &self.exploded_raw_canvas_tags,
                    &self.exploded_raw_region_tags,
                    self.exploded_view.grouping,
                );
                let has_any_host_prims = !self.collector.primitives.is_empty()
                    || !self.collector.canvas_primitives.is_empty();
                let has_untagged_tail = self.exploded_raw_prim_tags.len()
                    < self.collector.primitives.len()
                    || self.exploded_raw_canvas_tags.len() < self.collector.canvas_primitives.len();
                let need_z16_fallback = (self.exploded_raw_prim_tags.is_empty()
                    && has_any_host_prims)
                    || (compaction.layer_count <= 1
                        && crate::exploded_view::primitives_have_distinct_z16(
                            &self.collector.primitives,
                            &self.collector.canvas_primitives,
                        ));
                if need_z16_fallback {
                    compaction = crate::exploded_view::compact_exploded_layers_from_z16(
                        &self.collector.primitives,
                        &self.collector.canvas_primitives,
                        &regions,
                        self.exploded_view.grouping,
                    );
                } else if has_untagged_tail {
                    // 混合场景存在尾部未打标图元时，将已打标与未打标项归入同一键空间统一压实，
                    // 确保 GPU 侧表、HUD 层计数、active_layers 与 HitRegion 射线层号 100% 同源。
                    compaction = crate::exploded_view::compact_exploded_layers_unified(
                        &self.exploded_raw_prim_tags,
                        &self.exploded_raw_canvas_tags,
                        &self.exploded_raw_region_tags,
                        &self.collector.primitives,
                        &self.collector.canvas_primitives,
                        &regions,
                        self.exploded_view.grouping,
                    );
                }
                self.exploded_view.compaction = compaction;
                // 图层元数据与同色背景层归并：必须早于 HitRegion 层号回填，保证渲染/拾取/HUD 同源。
                if let Some(pal) = exploded_palette.as_ref() {
                    self.exploded_view.analyze_layers(
                        &self.collector.primitives,
                        &self.collector.canvas_primitives,
                        host_content_vp.size,
                        pal,
                    );
                }
                for (idx, region) in regions.iter_mut().enumerate() {
                    if region.layer != unbound_input::DEBUG_LAYER {
                        if let Some(&layer) = self.exploded_view.compaction.region_layers.get(idx) {
                            region.exploded_layer = layer;
                        }
                    }
                }
                exploded_layer_table = self.exploded_view.compaction.prim_layers.clone();
                exploded_layer_table.truncate(self.collector.primitives.len());
                exploded_canvas_layers = self.exploded_view.compaction.canvas_prim_layers.clone();
                exploded_canvas_layers.truncate(self.collector.canvas_primitives.len());
                let popup_layer = self.exploded_view.compaction.popup_layer;
                let compacted_layer_count = self.exploded_view.compaction.layer_count;
                let max_compacted_layer = self
                    .exploded_view
                    .compaction
                    .active_layers
                    .last()
                    .copied()
                    .unwrap_or(0);

                let is_exiting = matches!(
                    self.exploded_view.phase,
                    crate::exploded_view::ExplodedPhase::Exiting
                );
                let need_adaptive_spacing = !is_exiting
                    && compacted_layer_count > 0
                    && !self.exploded_view.user_custom_z_spacing
                    && (self.exploded_view.needs_initial_adaptive_spacing
                        || (compacted_layer_count > 1
                            && self.exploded_view.camera.z_spacing <= 0.0
                            && self.exploded_view.transition.is_none()));
                if need_adaptive_spacing {
                    let adaptive = unbound_input::ExplodedCamera::adaptive_z_spacing(usize::from(
                        compacted_layer_count,
                    ));
                    if let Some(tr) = self.exploded_view.transition.as_mut() {
                        if !tr.exiting {
                            tr.to.z_spacing = adaptive;
                        }
                    } else {
                        self.exploded_view.camera.set_z_spacing(adaptive);
                    }
                    self.exploded_view.needs_initial_adaptive_spacing = false;
                }
                if self.exploded_view.needs_initial_fit
                    && !self.exploded_view.user_adjusted_camera
                    && !is_exiting
                    && host_content_vp.size.x > 1.0
                    && host_content_vp.size.y > 1.0
                {
                    if let Some(tr) = self.exploded_view.transition {
                        if !tr.exiting {
                            let fitted = self.exploded_view.compute_fitted_snapshot(
                                tr.to,
                                host_content_vp.size,
                                max_compacted_layer,
                            );
                            if let Some(tr_mut) = self.exploded_view.transition.as_mut() {
                                tr_mut.to = fitted;
                            }
                        }
                    } else {
                        let max_z = f32::from(max_compacted_layer)
                            * self.exploded_view.camera.z_spacing.max(0.0);
                        self.exploded_view.camera.fit_to_stack(
                            host_content_vp.size,
                            max_z,
                            crate::exploded_view::EXPLODED_FIT_HUD_TOP_PX,
                            crate::exploded_view::EXPLODED_FIT_HUD_BOTTOM_PX,
                            crate::exploded_view::EXPLODED_FIT_MARGIN_RATIO,
                        );
                    }
                    self.exploded_view.needs_initial_fit = false;
                }

                // 为脱离主窗渲染的独立原生 OS 浮窗（`active_native_popups`）补发 3D 半透明线框占位。
                if !self.active_native_popups.is_empty() {
                    let scale = self.ctx.effective_scale().max(1e-3);
                    let popup_rects: Vec<Rect> = self
                        .active_native_popups
                        .values()
                        .map(|cfg| {
                            Rect::new(
                                host_offset.x + cfg.screen_rect.x as f32 / scale,
                                host_offset.y + cfg.screen_rect.y as f32 / scale,
                                cfg.screen_rect.width as f32 / scale,
                                cfg.screen_rect.height as f32 / scale,
                            )
                        })
                        .collect();
                    if let Some(pal) = exploded_palette.as_ref() {
                        let (p_prims, p_layers) =
                            crate::exploded_view::build_native_popup_placeholder_primitives(
                                &popup_rects,
                                popup_layer,
                                pal,
                            );
                        self.collector.primitives.extend(p_prims);
                        exploded_layer_table.extend(p_layers);
                    }
                }

                // 若刚刚开启 Freeze Frame，在此捕获宿主 3D 场景与压实层表快照。
                if self.exploded_view.pending_freeze_capture {
                    let mut frozen_prims = self.collector.canvas_primitives.clone();
                    frozen_prims.extend_from_slice(&self.collector.primitives);
                    let mut frozen_layers = exploded_canvas_layers.clone();
                    frozen_layers.extend_from_slice(&exploded_layer_table);
                    self.exploded_view.frozen_frame =
                        Some(crate::exploded_view::FrozenExplodedFrame {
                            host_primitives: frozen_prims,
                            host_payloads: self.collector.payloads.clone(),
                            host_transforms: self.collector.transforms.clone(),
                            host_clips: self.collector.clips.clone(),
                            host_backdrops: self.backdrops.clone(),
                            host_regions: regions.clone(),
                            layer_table: frozen_layers,
                            active_layers: self.exploded_view.compaction.active_layers.clone(),
                            zband_boundary_layers: self
                                .exploded_view
                                .compaction
                                .zband_boundary_layers
                                .clone(),
                            layer_count: self.exploded_view.compaction.layer_count,
                            popup_layer: self.exploded_view.compaction.popup_layer,
                            node_layers: self.exploded_view.compaction.node_layers.clone(),
                            node_has_visible_prims: self
                                .exploded_view
                                .compaction
                                .node_has_visible_prims
                                .clone(),
                            devtools_snapshot: None,
                        });
                    self.exploded_view.pending_freeze_capture = false;
                }
            }
            exploded_3d_end_before_canvas = self.collector.primitives.len();
        } else {
            self.exploded_view.last_gpu_config = None;
        }

        // DevTools 覆盖层 + 调试检查器循环：在 `router.set_regions(regions)` 之前执行，
        // 保证四路快照采集发生在 DevTools 自身图元/热区注入之前（零自污染），
        // 同时将 `DEBUG_LAYER` 面板热区写入本帧命中表以阻断穿透点击。
        self.inspector.devtools_mut().exploded_view_active = exploded_active;
        let inspector_active = self.inspector.enabled() || self.debug_sanitizers;
        if inspector_active {
            self.inspector.tick(dt);
            let docked = self.inspector.devtools().dock.is_docked();
            let window_pointer = self.ctx.pointer + host_offset;
            let pointer_in_devtools_panel = self.inspector.enabled()
                && docked
                && self
                    .devtools_layout()
                    .panel_rect
                    .contains_point(window_pointer);
            // 仅当当前面板需要元素树或开启拾取/布局边界/热区/体检时才遍历 `UiWorld` 计算屏幕几何，
            // 停留在 `Performance` / `VRAM` 面板时跳过全量树构建以消除观察者效应。
            let needs_element_tree = {
                let dt = self.inspector.devtools();
                self.debug_sanitizers
                    || dt.pick_mode.is_active()
                    || dt.show_layout_bounds
                    || dt.show_hit_regions
                    || matches!(
                        dt.active_panel,
                        unbound_devtools::DevToolsPanel::Elements
                            | unbound_devtools::DevToolsPanel::Console
                    )
            };
            let screen_geometry =
                if needs_element_tree || self.inspector.devtools().pick_mode.is_active() {
                    let scroll_offsets = self.collect_scroll_offsets();
                    inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets)
                } else {
                    inspector::NodeScreenGeometry::default()
                };
            // 仅在元素拾取模式激活且指针位于页面区域时更新页面拾取缓存，避免非拾取态每帧持续拾取。
            if !pointer_in_devtools_panel && self.inspector.devtools().pick_mode.is_element() {
                self.inspector.update(
                    &self.world,
                    &regions,
                    window_pointer,
                    host_offset,
                    &screen_geometry,
                );
            } else {
                let _ = self.inspector.clear_pick();
            }
            if self.debug_sanitizers {
                let frame = inspector::capture_frame(&self.world, self.ctx.viewport);
                let report = unbound_headless::Harness::run(&frame);
                self.inspector.set_diagnostics(&report.diagnostics);
            } else {
                self.inspector.clear_diagnostics();
            }
            if self.inspector.enabled() {
                let next_locale = self.ctx.locale();
                let dt_state = self.inspector.devtools_mut();
                if dt_state.locale != next_locale {
                    dt_state.locale = next_locale;
                    dt_state.refresh_context_menu_labels();
                }
                let theme_set = unbound_theme::ThemeSet::for_product_with_system_accent(
                    self.ctx.preset,
                    self.ctx.accent,
                    self.ctx.resolved_system_accent(),
                );
                let theme_lut =
                    unbound_theme::ThemeLut::from_palette(theme_set.palette(self.ctx.theme));
                let mut snapshot = {
                    let i18n = self.ctx.i18n();
                    self.inspector.build_snapshot_with_tree(
                        &self.world,
                        &self.collector.semantics,
                        &self.collector,
                        &theme_lut,
                        self.performance.snapshot(),
                        Some(&self.performance),
                        &self.last_layout_stats,
                        self.full_viewport,
                        &i18n,
                        &screen_geometry,
                        needs_element_tree,
                    )
                };
                self.populate_frame_snapshot(&mut snapshot);
                if exploded_active {
                    // 回填图层树代表节点名称/树深（快照构建完成后同帧可用）。
                    self.exploded_view.fill_layer_names(&snapshot);
                }
                // 补充本帧已移出的宿主热区矩形（排除 DEBUG_LAYER 与 DevTools 自身键）；
                // 未构建元素树时仅统计热区数量而不分配矩形向量。
                let hit_region_count = if needs_element_tree {
                    let host_hit_rects: Vec<Rect> = regions
                        .iter()
                        .filter(|r| {
                            r.layer != unbound_input::DEBUG_LAYER
                                && !unbound_devtools::is_devtools_key(r.node)
                                && r.bounds.size.x > 0.0
                                && r.bounds.size.y > 0.0
                        })
                        .map(|r| r.bounds)
                        .collect();
                    let count = host_hit_rects.len();
                    snapshot.hit_region_rects = host_hit_rects;
                    count
                } else {
                    regions
                        .iter()
                        .filter(|r| {
                            r.layer != unbound_input::DEBUG_LAYER
                                && !unbound_devtools::is_devtools_key(r.node)
                                && r.bounds.size.x > 0.0
                                && r.bounds.size.y > 0.0
                        })
                        .count()
                };

                // 若处于左侧停靠，将快照节点与盒模型矩形平移 `+host_offset`，使画布高亮与渲染内容严格对齐。
                if host_offset.x.abs() > 1e-4 || host_offset.y.abs() > 1e-4 {
                    for node in &mut snapshot.nodes {
                        node.world_rect = node.world_rect.translate(host_offset);
                        if let Some(clip) = node.clip_rect.as_mut()
                            && !clip.is_empty()
                        {
                            *clip = clip.translate(host_offset);
                        }
                    }
                    if let Some(sel) = snapshot.selected.as_mut() {
                        sel.box_model.margin_rect =
                            sel.box_model.margin_rect.translate(host_offset);
                        sel.box_model.border_rect =
                            sel.box_model.border_rect.translate(host_offset);
                        sel.box_model.padding_rect =
                            sel.box_model.padding_rect.translate(host_offset);
                        sel.box_model.content_rect =
                            sel.box_model.content_rect.translate(host_offset);
                        if let Some(clip) = sel.clip_rect.as_mut()
                            && !clip.is_empty()
                        {
                            *clip = clip.translate(host_offset);
                        }
                    }
                    for v in &mut snapshot.violations {
                        v.rect = v.rect.translate(host_offset);
                    }
                    if let Some(fc) = snapshot.frame_capture.as_mut() {
                        for prim in &mut fc.primitives {
                            prim.bounds[0] += host_offset.x;
                            prim.bounds[1] += host_offset.y;
                        }
                    }
                }

                let perf_snap = self.performance.snapshot();
                let render_us = (perf_snap.cpu.render_ms.max(0.0) * 1000.0) as u64;
                {
                    let dt_mut = self.inspector.devtools_mut();
                    if needs_element_tree {
                        dt_mut.sync_default_roots(&snapshot.nodes);
                        dt_mut.sync_search_matches(&snapshot);
                    }
                    dt_mut.sync_perf_from_snapshot(
                        perf_snap,
                        self.last_layout_stats.total_us(),
                        render_us,
                        hit_region_count,
                        self.host_glyph_count as usize,
                    );
                }

                let scale = self.ctx.effective_scale();
                let mut text_ctx = unbound_widgets::TextCtx {
                    engine: &mut self.text_engine,
                    cache: &mut self.glyph_cache,
                    atlas_clock: self.frame_count,
                    raster_scale: scale,
                    caret_blink_visible: true,
                };

                // 若爆炸视图激活，向快照注入压实层号与 ZBand，并在不污染 2D 非 Pick 契约的前提下注入 3D 非阻断悬停键。
                if exploded_active {
                    let node_layers = self.exploded_view.active_node_layers();
                    for node in &mut snapshot.nodes {
                        if let Some(world_id) =
                            crate::exploded_host::find_world_node_by_key_in_world(
                                &self.world,
                                node.key,
                            )
                        {
                            if let Some(&(layer, z_band)) = node_layers.get(&world_id) {
                                node.exploded_layer = layer;
                                node.z_band = z_band;
                            }
                        }
                    }
                    if let Some(sel) = snapshot.selected.as_mut() {
                        if let Some(matched) = snapshot.nodes.iter().find(|n| n.key == sel.key) {
                            sel.exploded_layer = matched.exploded_layer;
                            sel.z_band = matched.z_band;
                        }
                    }
                    snapshot.hovered_node_key = self.exploded_view.hovered_3d_node_key;

                    // 无 UiWorld 场景（如 apps/showcase）：若 3D 悬停或选中键未在 UiWorld 节点表中，
                    // 回退使用匹配的非 DEBUG_LAYER HitRegion（bounds + exploded_layer）注入快照，
                    // 驱动 3D 盒模型高亮框与 2D 投影浮标标签正常发射。
                    let find_host_region = |target_key: u64, preferred_layer: Option<u16>| {
                        regions
                            .iter()
                            .filter(|r| {
                                r.layer != unbound_input::DEBUG_LAYER
                                    && !unbound_devtools::is_devtools_key(r.node)
                                    && r.node == target_key
                                    && r.bounds.size.x > 0.0
                                    && r.bounds.size.y > 0.0
                            })
                            .max_by_key(|r| {
                                (
                                    preferred_layer.is_some_and(|l| r.exploded_layer == l),
                                    r.exploded_layer,
                                    r.z,
                                )
                            })
                    };
                    if let Some(hov_key) = snapshot.hovered_node_key {
                        if !snapshot.nodes.iter().any(|n| n.key == hov_key) {
                            if let Some(region) =
                                find_host_region(hov_key, self.exploded_view.hovered_3d_layer)
                            {
                                let z16 = u16::try_from(region.z).unwrap_or(u16::MAX);
                                let layer = self
                                    .exploded_view
                                    .hovered_3d_layer
                                    .unwrap_or(region.exploded_layer);
                                snapshot.nodes.push(unbound_devtools::DevToolsNodeItem {
                                    key: hov_key,
                                    parent_key: None,
                                    depth: 0,
                                    has_children: false,
                                    tag: "HitRegion".to_string(),
                                    label: format!("#{hov_key}"),
                                    semantic_id: None,
                                    display_name: None,
                                    tree_path: format!("HitRegion#{hov_key}"),
                                    world_rect: region.bounds,
                                    clip_rect: region.clip.map(|c| c.rect),
                                    primitive_count: 0,
                                    has_violation: false,
                                    is_hidden: false,
                                    is_portal: false,
                                    exploded_layer: layer,
                                    z_band: unbound_devtools::ExplodedZBand::from_z(z16),
                                });
                            }
                        }
                    }
                    if snapshot.selected.is_none() {
                        if let Some(sel_key) = self.inspector.devtools().selected_key {
                            if let Some(region) = find_host_region(sel_key, None) {
                                let z16 = u16::try_from(region.z).unwrap_or(u16::MAX);
                                let z_band = unbound_devtools::ExplodedZBand::from_z(z16);
                                let box_model = unbound_devtools::BoxModelMetrics::from_border_rect(
                                    region.bounds,
                                    [0.0; 4],
                                    [0.0; 4],
                                    [0.0; 4],
                                );
                                snapshot.selected =
                                    Some(unbound_devtools::DevToolsSelectedDetail {
                                        key: sel_key,
                                        tag: "HitRegion".to_string(),
                                        label: format!("#{sel_key}"),
                                        semantic_id: None,
                                        i18n_key: None,
                                        display_name: None,
                                        tree_path: format!("HitRegion#{sel_key}"),
                                        source_loc: String::new(),
                                        box_model,
                                        clip_rect: region.clip.map(|c| c.rect),
                                        style_groups: Vec::new(),
                                        a11y: None,
                                        missing_a11y_reason: None,
                                        primitive_count: 0,
                                        exploded_layer: region.exploded_layer,
                                        z_band,
                                    });
                                if !snapshot.nodes.iter().any(|n| n.key == sel_key) {
                                    snapshot.nodes.push(unbound_devtools::DevToolsNodeItem {
                                        key: sel_key,
                                        parent_key: None,
                                        depth: 0,
                                        has_children: false,
                                        tag: "HitRegion".to_string(),
                                        label: format!("#{sel_key}"),
                                        semantic_id: None,
                                        display_name: None,
                                        tree_path: format!("HitRegion#{sel_key}"),
                                        world_rect: region.bounds,
                                        clip_rect: region.clip.map(|c| c.rect),
                                        primitive_count: 0,
                                        has_violation: false,
                                        is_hidden: false,
                                        is_portal: false,
                                        exploded_layer: region.exploded_layer,
                                        z_band,
                                    });
                                }
                            }
                        }
                    }
                }

                // 1. 发射 Z 65_000..=65_199 严格互斥零热区高亮叠层：
                //    - Frame / PickMode::Pixel 抑制盒模型并在 65_016..=65_019 绘 Draw/Scissor 框、65_024..=65_029 绘物理像素十字准星与标牌；
                //    - 爆炸视图激活时拆分 3D 盒模型（尾部注入 3D 段）与 2D 投影标签（留 2D 叠加段）；
                //    - 常规 2D Elements / PickMode::Element 绘四层盒模型。
                if self.inspector.is_frame_highlight_exclusive() {
                    let highlight_out = self
                        .inspector
                        .emit_frame_highlight_overlay_with_surface_context(
                            &snapshot,
                            host_offset,
                            scale,
                            self.ctx.surface_context().with_supports_backdrop(false),
                        );
                    let hl_payload_base = self.collector.payloads.len() as u32;
                    self.collector.payloads.extend(highlight_out.payloads);
                    for mut prim in highlight_out.primitives {
                        if hl_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(hl_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                } else if exploded_active {
                    let projection = unbound_devtools::ExplodedHighlightProjection {
                        view_proj: self
                            .exploded_view
                            .camera
                            .view_proj_matrix(host_content_vp.size),
                        host_content_vp,
                        z_spacing: self.exploded_view.camera.z_spacing,
                        z_epsilon: unbound_devtools::ExplodedHighlightProjection::DEFAULT_Z_EPSILON,
                    };
                    let split_hl =
                        unbound_devtools::emit_devtools_exploded_highlight_overlay_with_text_ctx(
                            &snapshot,
                            self.inspector.devtools(),
                            &projection,
                            &mut text_ctx,
                        );
                    // 1a. 3D 目标平面框体追加至 3D 段尾部并同步写入层表。
                    let world_hl_payload_base = self.collector.payloads.len() as u32;
                    self.collector
                        .payloads
                        .extend(split_hl.world_space_highlights.output.payloads);
                    for (idx, mut prim) in split_hl
                        .world_space_highlights
                        .output
                        .primitives
                        .into_iter()
                        .enumerate()
                    {
                        if world_hl_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(world_hl_payload_base);
                        }
                        self.collector.primitives.push(prim);
                        let layer = split_hl
                            .world_space_highlights
                            .prim_layers
                            .get(idx)
                            .copied()
                            .unwrap_or(0);
                        exploded_layer_table.push(unbound_gpu::pack_exploded_layer_entry(layer, 0));
                    }
                    exploded_3d_end_before_canvas = self.collector.primitives.len();

                    // 1b. 2D 清晰信息标签留在 2D 屏幕叠加段。
                    let label_payload_base = self.collector.payloads.len() as u32;
                    self.collector
                        .payloads
                        .extend(split_hl.screen_space_labels.payloads);
                    for mut prim in split_hl.screen_space_labels.primitives {
                        if label_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(label_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                } else {
                    let highlight_out =
                        unbound_devtools::emit_devtools_highlight_overlay_with_text_ctx(
                            &snapshot,
                            self.inspector.devtools(),
                            &mut text_ctx,
                        );
                    let hl_clip_base = u32::try_from(self.collector.clips.len())
                        .unwrap_or(unbound_gpu::data::CLIP_NONE.saturating_sub(1));
                    self.collector.clips.extend(highlight_out.clips);
                    let hl_payload_base = self.collector.payloads.len() as u32;
                    self.collector.payloads.extend(highlight_out.payloads);
                    for mut prim in highlight_out.primitives {
                        if hl_clip_base != 0 && prim.clip_idx != unbound_gpu::data::CLIP_NONE {
                            prim.clip_idx = prim.clip_idx.saturating_add(hl_clip_base);
                        }
                        if hl_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(hl_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                }

                // 2. 仅在停靠模式下于宿主窗口发射可交互 DevTools 面板（Z 65_200..=65_535）；
                //    `Undocked` 独立窗口模式下宿主窗口仅渲染高亮叠层，面板由独立原生窗口负责渲染。
                self.pending_docked_vram_preview = None;
                self.pending_docked_preview_slots = [None, None];
                if docked {
                    crate::crash::GLOBAL_FLIGHT_RECORDER
                        .set_phase(crate::crash::FlightFramePhase::DevTools);
                    self.inspector
                        .devtools_mut()
                        .prepare_trees_for_frame(&snapshot);
                    let mut panel_out = unbound_devtools::emit_devtools_panel_with_text_ctx(
                        &snapshot,
                        self.inspector.devtools(),
                        &mut text_ctx,
                        self.ctx.surface_context().with_supports_backdrop(false),
                    );
                    resolve_widget_output_icons(
                        &mut panel_out.output,
                        &mut self.icon_atlas,
                        &mut text_ctx,
                        &mut self.collector.transforms,
                        None,
                        scale,
                        self.ctx.theme == ThemeKind::HighContrast,
                    );
                    let merged = crate::devtools_host::merge_devtools_panel_output(
                        panel_out,
                        &mut self.collector.primitives,
                        &mut self.collector.payloads,
                        &mut self.collector.clips,
                        &mut regions,
                        &mut self.collector.inspector_params,
                        &mut self.collector.focus_tree,
                        &mut self.focus,
                    );
                    crate::devtools_host::attach_frame_preview_inspector_params(
                        self.inspector.devtools(),
                        &merged.preview_slots,
                        &merged.preview_primitive_indices,
                        &self.collector.primitives,
                        &mut self.collector.payloads,
                        &mut self.collector.inspector_params,
                    );
                    self.devtools_docked_focused_rect = merged.focused_rect;
                    self.sync_focus_context();
                    self.sync_devtools_focus_mirrors();
                    if let (Some(abs_idx), Some(binding)) = (
                        merged.vram_preview_primitive_index,
                        merged.vram_preview_binding,
                    ) {
                        self.pending_docked_vram_preview = Some((abs_idx, binding));
                    }
                    for slot_idx in 0..2 {
                        if let (Some(abs_idx), Some(binding)) = (
                            merged.preview_primitive_indices[slot_idx],
                            merged.preview_slots[slot_idx].clone(),
                        ) {
                            self.pending_docked_preview_slots[slot_idx] = Some((abs_idx, binding));
                        }
                    }

                    self.inspector.set_last_frame_state(
                        snapshot,
                        merged.layout,
                        merged.tree_content_height,
                        merged.detail_content_height,
                    );
                    self.inspector.set_last_frame_metrics(
                        merged.frame_layout,
                        merged.frame_events_content_height,
                        merged.frame_inspector_content_height,
                    );
                    self.inspector.set_last_scroll_areas(merged.scroll_areas);
                    self.inspector.sync_emitted_panel_state(
                        merged.selectable_spans,
                        merged.context_menu_rect,
                        merged.context_menu_item_rects,
                        merged.context_submenu_rect,
                        merged.context_submenu_item_rects,
                    );
                    self.inspector.devtools_mut().decay_copy_feedback_on_frame();
                } else {
                    let prev_layout = self.inspector.last_panel_layout().unwrap_or_default();
                    let prev_tree_h = self.inspector.last_tree_content_height();
                    let prev_detail_h = self.inspector.last_detail_content_height();
                    self.inspector.set_last_frame_state(
                        snapshot,
                        prev_layout,
                        prev_tree_h,
                        prev_detail_h,
                    );
                }
            }
        }

        // 发射独立于 `if docked` 门控的双胶囊 2D 悬浮 HUD（位于 2D 叠加段、`DEBUG_LAYER = 255`）。
        if exploded_active {
            let hud_scale = self.ctx.effective_scale();
            self.emit_exploded_hud_overlay(host_content_vp, &mut regions, hud_scale);
        }

        // 在 DevTools 快照构建与高亮/面板发射之后再注入 F9 托管性能浮层，彻底杜绝观察者效应污染。
        if self.performance.managed_overlay && self.performance.is_overlay_visible() {
            let viewport_rect = Rect::new(
                host_content_vp.origin.x,
                host_content_vp.origin.y,
                host_content_vp.size.x,
                host_content_vp.size.y,
            );
            let safe_insets = self.perf_monitor_safe_insets();
            let overlay_rect = self
                .performance
                .effective_overlay_rect(viewport_rect, safe_insets);
            let is_dragging = self.performance.is_dragging();
            let (hovered_key, pressed_key) = if self.performance.click_through {
                (None, None)
            } else {
                let hovered = self
                    .router
                    .hover()
                    .filter(|&k| is_perf_monitor_key(k))
                    .or(self.performance.last_hover_key);
                let pressed = self
                    .router
                    .pointer()
                    .pressed()
                    .filter(|&k| is_perf_monitor_key(k));
                (hovered, pressed)
            };
            let phase = if is_dragging || pressed_key.is_some() {
                unbound_widgets::PointerPhase::Pressed
            } else if hovered_key.is_some() {
                unbound_widgets::PointerPhase::Hovered
            } else {
                unbound_widgets::PointerPhase::Idle
            };
            let control = ControlState {
                phase,
                ..ControlState::default()
            };
            let mut desc = PerformanceMonitorDesc::floating(
                viewport_rect,
                self.performance.monitor_state.corner,
                self.performance.monitor_state.mode,
                self.performance.snapshot().clone(),
            )
            .with_rect(overlay_rect)
            .with_metric(self.performance.monitor_state.metric)
            .with_paused(self.performance.monitor_state.paused)
            .with_click_through(self.performance.click_through)
            .with_pointer_states(hovered_key, pressed_key);
            if self.ctx.theme == ThemeKind::HighContrast || is_dragging {
                desc = desc.with_acrylic(unbound_widgets::AcrylicPreset::Solid);
            }
            let scale = self.ctx.effective_scale();
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut self.text_engine,
                cache: &mut self.glyph_cache,
                atlas_clock: self.frame_count,
                raster_scale: scale,
                caret_blink_visible: true,
            };
            let mut out = unbound_widgets::emit_performance_monitor_with_shaper(
                MANAGED_PERF_MONITOR_KEY,
                &desc,
                control,
                |text, r, size, weight, align_x, align_y| {
                    text_ctx.shape_line(text, r, size, weight, align_x, align_y)
                },
            );
            // 解析 F9 幽灵工具按钮的标准 `FluentIcon` 图标指令。
            resolve_widget_output_icons(
                &mut out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.collector.transforms,
                None,
                scale,
                self.ctx.theme == ThemeKind::HighContrast,
            );
            let perf_focus_payload = crate::performance::build_perf_monitor_focus_payload(
                &out,
                self.performance.monitor_state.mode,
                self.performance.click_through,
            );
            // 与 `out.sub_a11y` 同源单一真值同步 F9 Tooltip 锚点；`click_through` 下零锚点零 Tooltip。
            self.managed_tooltip
                .registered_anchors
                .retain(|k, _| !is_perf_monitor_key(*k));
            self.performance.tooltip_anchors.clear();
            if !self.performance.click_through {
                for (anchor_key, a11y_node) in &out.sub_a11y {
                    if !a11y_node.label.is_empty() {
                        self.managed_tooltip
                            .registered_anchors
                            .insert(*anchor_key, unbound_widgets::TOOLTIP_DELAY_MS as u64);
                        self.performance.tooltip_anchors.push((
                            *anchor_key,
                            a11y_node.label.clone(),
                            a11y_node.bounds,
                        ));
                    }
                }
            } else if self
                .managed_tooltip
                .active_anchor
                .is_some_and(is_perf_monitor_key)
            {
                let now_ms = self.now_ms();
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
            // 显式解析 `out.surfaces` 底板与阴影并前置压入 `collector.primitives`；
            // 背板请求写入 `collector.backdrops`（在 `host_backdrop_count` 冻结之后），
            // 确保不会被帧末 `self.backdrops.clear()` 覆盖且零污染宿主背板计数。
            let mut surface_ctx = self.ctx.surface_context();
            if is_dragging {
                surface_ctx = surface_ctx.with_supports_backdrop(false);
            }
            for mut chrome in out.surfaces {
                if chrome.node == 0 {
                    chrome.node = MANAGED_PERF_MONITOR_KEY;
                }
                if is_dragging {
                    chrome = chrome.with_override(unbound_widgets::SurfaceOverride::Style(
                        unbound_theme::SurfaceStyle::Solid,
                    ));
                }
                let resolved = chrome.resolve(surface_ctx);
                if let Some(req) = resolved.backdrop {
                    self.collector.backdrops.push(req);
                }
                self.collector.primitives.extend(resolved.primitives);
            }
            let payload_base = self.collector.payloads.len() as u32;
            self.collector.payloads.extend(out.payloads);
            for mut prim in out.primitives {
                if payload_base != 0 && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                {
                    prim.extra_payload_idx = prim.extra_payload_idx.saturating_add(payload_base);
                }
                self.collector.primitives.push(prim);
            }
            if let Some(mut hit) = out.hit {
                hit.layer = unbound_input::DEBUG_LAYER;
                regions.push(hit);
            }
            for mut sub in out.sub_hits {
                sub.layer = unbound_input::DEBUG_LAYER;
                regions.push(sub);
            }
            if !self.performance.click_through {
                let _ = crate::devtools_input_host::replay_perf_monitor_focus_and_emit_adorner(
                    perf_focus_payload,
                    &mut self.collector.focus_tree,
                    &mut self.focus,
                    &mut self.collector.primitives,
                    &mut self.collector.clips,
                );
                self.sync_focus_context();
                // 直连 `self.managed_tooltip` 渲染纯穿透、不抢焦的 F9 Tooltip，
                // 深度严格位于 `PERF_MONITOR_TOOLTIP_Z_BASE`（高于浮层本体且低于双层 `FocusRing`）。
                let active_perf_tip = if self.ctx.window_focused && !is_dragging {
                    self.managed_tooltip.visible_anchor().and_then(|anchor| {
                        self.performance
                            .tooltip_anchor(anchor)
                            .map(|(text, rect)| (anchor, text.to_owned(), rect))
                    })
                } else {
                    None
                };
                if let Some((tip_anchor, tip_text, anchor_rect)) = active_perf_tip {
                    let tip_key = mix_key(tip_anchor, 0x4639_5449_5000);
                    let mut tip_text_ctx = unbound_widgets::TextCtx {
                        engine: &mut self.text_engine,
                        cache: &mut self.glyph_cache,
                        atlas_clock: self.frame_count,
                        raster_scale: scale,
                        caret_blink_visible: true,
                    };
                    let mut tip_desc = unbound_widgets::TooltipDesc::labeled(
                        anchor_rect,
                        viewport_rect,
                        &tip_text,
                    )
                    .measured_with_text_ctx(&mut tip_text_ctx);
                    tip_desc.z = unbound_abi::PERF_MONITOR_TOOLTIP_Z_BASE;
                    let (mut tip_out, _) = tip_desc.render_with_text_ctx(
                        tip_key,
                        tip_anchor,
                        ControlState::default(),
                        &mut tip_text_ctx,
                    );
                    tip_out.hit = None;
                    tip_out.sub_hits.clear();
                    tip_out.focusable = false;
                    tip_out.focus_emits.clear();
                    resolve_widget_output_icons(
                        &mut tip_out,
                        &mut self.icon_atlas,
                        &mut tip_text_ctx,
                        &mut self.collector.transforms,
                        None,
                        scale,
                        self.ctx.theme == ThemeKind::HighContrast,
                    );
                    let tip_surface_ctx = self.ctx.surface_context();
                    for mut chrome in tip_out.surfaces {
                        if chrome.node == 0 {
                            chrome.node = tip_key;
                        }
                        let resolved = chrome.resolve(tip_surface_ctx);
                        if let Some(req) = resolved.backdrop {
                            self.collector.backdrops.push(req);
                        }
                        self.collector.primitives.extend(resolved.primitives);
                    }
                    let tip_payload_base = self.collector.payloads.len() as u32;
                    self.collector.payloads.extend(tip_out.payloads);
                    for mut prim in tip_out.primitives {
                        if tip_payload_base != 0
                            && unbound_widgets::WidgetOutput::primitive_uses_payload(&prim)
                        {
                            prim.extra_payload_idx =
                                prim.extra_payload_idx.saturating_add(tip_payload_base);
                        }
                        self.collector.primitives.push(prim);
                    }
                }
            } else {
                debug_assert!(perf_focus_payload.is_empty());
            }
        } else {
            self.performance.tooltip_anchors.clear();
            self.managed_tooltip
                .registered_anchors
                .retain(|k, _| !is_perf_monitor_key(*k));
            if self
                .managed_tooltip
                .active_anchor
                .is_some_and(is_perf_monitor_key)
            {
                let now_ms = self.now_ms();
                let _ = self.managed_tooltip.hide(&mut self.timers, now_ms);
            }
        }

        if exploded_active {
            let resolver = self.exploded_view.build_raycast_resolver(host_content_vp);
            self.router.set_exploded_resolver(Some(resolver));
        } else if self.router.exploded_resolver().is_some() {
            self.router.set_exploded_resolver(None);
        }
        let skip_hit_router = !self.last_frame_ran_layout
            && !self.force_rebuild
            && !inspector_active
            && !exploded_active
            && regions.as_slice() == self.router.regions();
        if skip_hit_router {
            self.hit_router_skipped_frames = self.hit_router_skipped_frames.saturating_add(1);
        } else {
            self.router.set_regions(regions);
        }
        // 帧末命中区域更新后立即同步路由悬停态，避免 `ctx.hovered` 与 `router.hover()` 出现 1 帧相位差闪烁。
        self.sync_router_context();
        self.sync_focus_context();
        self.sync_overlay_context();
        self.sync_mounted_widgets_context();
        self.sync_layout_parents_context();

        // 帧末执行 `OverlayStackAudit` 4 条浮层硬不变量审计，调试构建输出结构化告警（ADR-0126 / #2199）。
        let overlay_audit = crate::testing::audit_overlay_stack(self);
        #[cfg(debug_assertions)]
        if !overlay_audit.is_clean() {
            for violation in overlay_audit.violations() {
                tracing::warn!(
                    target: "unbound_app::overlay_audit",
                    kind = ?violation.kind,
                    overlay_key = violation.overlay_key,
                    node_key = violation.node_key,
                    detail = %violation.detail,
                    "overlay stack frame invariant violation"
                );
            }
        }
        self.last_overlay_audit = overlay_audit;

        // 仅图元*索引指向*的表决定切片修补（slice patch）能否修复图元池。
        // 负载变更（字形、渐变）通过 `aux_changed` 单独上传，因此在文本字段中
        // 打字可以持续修补图元池，而无需重发整个图元池。
        //
        let upload_prep_started = Instant::now();
        let canvas_count = self.collector.finalize_canvas_layer() as usize;
        self.host_primitive_count = host_ui_primitive_count.saturating_add(canvas_count);
        if exploded_active {
            let mut full_layer_table =
                Vec::with_capacity(canvas_count + exploded_layer_table.len());
            if canvas_count > 0 {
                if exploded_canvas_layers.len() >= canvas_count {
                    full_layer_table.extend_from_slice(&exploded_canvas_layers[..canvas_count]);
                } else {
                    full_layer_table.extend_from_slice(&exploded_canvas_layers);
                    let pad = exploded_canvas_layers.last().copied().unwrap_or(0);
                    full_layer_table.resize(canvas_count, pad);
                }
            }
            full_layer_table.extend_from_slice(&exploded_layer_table);
            // 逐层可见性：把被隐藏层写入紧凑侧表高 16 位 `EXPLODED_NODE_FLAG_HIDDEN`。
            self.exploded_view
                .apply_layer_visibility(&mut full_layer_table);
            let seg3d_count =
                u32::try_from(exploded_3d_end_before_canvas.saturating_add(canvas_count))
                    .unwrap_or(u32::MAX);
            if let Some(pal) = exploded_palette.as_ref() {
                self.exploded_view.last_gpu_config = Some(self.exploded_view.build_gpu_config(
                    host_content_vp,
                    self.full_viewport,
                    host_offset,
                    seg3d_count,
                    full_layer_table,
                    pal,
                ));
            }
        }
        if canvas_count > 0 {
            for (idx, _, _) in &mut self.last_blur_primitive_targets {
                *idx += canvas_count;
            }
            for slot in &mut self.retained_anim_slots {
                slot.prim_range.0 = slot.prim_range.0.saturating_add(canvas_count);
                slot.prim_range.1 = slot.prim_range.1.saturating_add(canvas_count);
            }
        }
        let transforms_changed = self.collector.transforms != self.previous_transforms;
        let clips_changed = self.collector.clips != self.previous_clips;
        // 仅 `clips_changed` 触发整帧结构重建；`transforms_changed` 解耦为 `aux_changed`，
        // 由双表 `diff_primitives_with_damage` 精准求交局部脏矩形（Tier A/B 命中局部重绘，不退化全屏）。
        let structure_changed = clips_changed;
        let inspector_params_changed =
            self.collector.inspector_params != self.previous_inspector_params;
        let compare_diff_params_changed =
            self.compare_diff_params != self.previous_compare_diff_params;
        let aux_changed = self.collector.payloads != self.previous_payloads
            || transforms_changed
            || inspector_params_changed
            || compare_diff_params_changed;
        let phys_vp = self.ctx.physical_viewport();
        let phys_w = phys_vp.x.max(1.0).round() as u32;
        let phys_h = phys_vp.y.max(1.0).round() as u32;
        let diff_with_damage = diff_primitives_with_damage(
            &self.previous_primitives,
            &self.collector.primitives,
            &self.previous_payloads,
            &self.collector.payloads,
            &self.previous_transforms,
            &self.collector.transforms,
            &self.collector.clips,
            structure_changed || self.force_rebuild,
            self.ctx.effective_scale(),
            phys_w,
            phys_h,
        );
        let diff = diff_with_damage.diff;
        let dirty_in_place = self.asset_hub.take_dirty_in_place_external_handles();
        let mut damage_rect = if inspector_params_changed || compare_diff_params_changed {
            None
        } else {
            diff_with_damage.damage
        };
        if !dirty_in_place.is_empty()
            && let Some(ref mut acc_damage) = damage_rect
        {
            let scale = self.ctx.effective_scale();
            for handle in dirty_in_place {
                if let Some((slot, _, _)) = self.asset_hub.external_texture_slot(handle) {
                    for prim in &self.collector.primitives {
                        if (prim.prim_type_and_flags & 0xFF) == unbound_gpu::PrimType::Image as u32
                            && (prim.border_token_or_tex == slot
                                || self
                                    .collector
                                    .payloads
                                    .get(prim.extra_payload_idx as usize)
                                    .and_then(GpuPayload::image_compare_diff_idx)
                                    .and_then(|idx| self.compare_diff_params.get(idx as usize))
                                    .is_some_and(|p| p.second_texture_slot == slot))
                        {
                            let rect = primitive_screen_damage_rect(
                                prim,
                                &self.collector.transforms,
                                scale,
                                phys_w,
                                phys_h,
                            );
                            *acc_damage = acc_damage.union(rect);
                        }
                    }
                }
            }
        }
        let cpu_redraw_tier =
            if !self.last_frame_ran_layout && !self.force_rebuild && !dirty.needs_rebuild() {
                self.tier1_zero_layout_frames = self.tier1_zero_layout_frames.saturating_add(1);
                CpuRedrawTier::Tier1ZeroLayout
            } else {
                CpuRedrawTier::FullRebuild
            };
        let bytes = diff.bytes(self.collector.primitives.len());

        self.previous_primitives.clear();
        self.previous_primitives
            .extend_from_slice(&self.collector.primitives);
        self.previous_payloads.clear();
        self.previous_payloads
            .extend_from_slice(&self.collector.payloads);
        self.previous_inspector_params.clear();
        self.previous_inspector_params
            .extend_from_slice(&self.collector.inspector_params);
        self.previous_compare_diff_params.clear();
        self.previous_compare_diff_params
            .extend_from_slice(&self.compare_diff_params);
        self.previous_transforms.clear();
        self.previous_transforms
            .extend_from_slice(&self.collector.transforms);
        self.previous_clips.clear();
        self.previous_clips.extend_from_slice(&self.collector.clips);
        let upload_prep_ms = upload_prep_started.elapsed().as_secs_f32() * 1000.0;
        self.last_frame_cpu_timing.view_ms = view_elapsed_ms;
        self.last_frame_cpu_timing.layout_ms = layout_elapsed_ms;
        self.last_frame_cpu_timing.upload_ms = upload_prep_ms;

        self.diff = diff.clone();
        self.backdrops.clear();
        self.backdrops.extend_from_slice(&self.collector.backdrops);
        // 本帧重建完毕后立即复位强制重建标志，避免 DevTools 开启期间每帧绕过早退与
        // `diff_primitives` 增量上传；若停靠面板存在瞬态提示倒计时则仅标 `PAINT`。
        self.force_rebuild = false;
        if self.inspector.enabled() && self.inspector.devtools().dock.is_docked() {
            let dt_state = self.inspector.devtools();
            let has_toast_ttl = dt_state.copy_feedback.is_some()
                || matches!(
                    dt_state.vram.export_state,
                    unbound_devtools::VramExportState::Completed { .. }
                        | unbound_devtools::VramExportState::Failed { .. }
                );
            if has_toast_ttl {
                self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            }
        }

        let video_surface_ops = self.asset_hub.drain_video_surface_ops(self.frame_count);
        let video_metrics = self.asset_hub.video_surface_metrics();
        let custom_viewports = self.custom_viewport_last_entries.clone();
        let active_custom_viewports = custom_viewports.len();
        let viewport_pass_dispatches =
            core::mem::take(&mut self.custom_viewport_pending_dispatches);
        let viewport_resize_count = core::mem::take(&mut self.custom_viewport_frame_resize_count);
        if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
            self.active_preview_custom_viewport_epoch =
                self.active_preview_custom_viewport_epoch.wrapping_add(1);
        }
        if self.asset_hub.finish_bc7_frame_lru() {
            self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            self.only_builtin_anim_dirty = false;
        }
        if self.scene_revision == 0 || !matches!(diff, SceneDiff::Identical) || aux_changed {
            self.scene_revision = self.scene_revision.wrapping_add(1).max(1);
        }
        self.last_damage_rect = damage_rect;
        self.last_cpu_redraw_tier = cpu_redraw_tier;

        FrameReport {
            diff,
            damage_rect,
            cpu_redraw_tier,
            dirty,
            primitives: self.collector.primitives.len(),
            bytes,
            aux_changed,
            backdrops: self.backdrops.clone(),
            atlas_uploads: self.collect_atlas_uploads(),
            external_texture_ops: self.take_external_texture_ops_merged(),
            managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
            video_surface_ops,
            texture_blurs: self.last_texture_blurs.clone(),
            video_frame_upload_count: video_metrics.frame_upload_count,
            video_frame_dropped_count: video_metrics.frame_dropped_count,
            active_video_surfaces: video_metrics.active_surfaces,
            video_vram_bytes: video_metrics.vram_bytes,
            video_eviction_count: video_metrics.eviction_count,
            video_upload_tier: video_metrics.upload_tier,
            custom_viewports,
            active_custom_viewports,
            viewport_pass_dispatches,
            viewport_resize_count,
            bc7_active_pages: self.asset_hub.bc7_active_pages(),
            bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
            bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
            bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
            bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
            bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
            bc7_ops: self.take_bc7_ops_merged(),
            tile_atlas_ops: self.take_tile_atlas_ops_merged(),
        }
    }

    /// 尝试执行 CPU Tier 2 内置动画槽位原语直写快路径（跳过 `app.view()`、布局与 `HitRouter`）。
    ///
    /// 若所有活跃动画槽位均按恒定图元数与载荷数原地修补成功，直接产出增量 `FrameReport`；
    /// 一旦检测到任一槽位图元数/载荷数/结构变化，完整恢复缓冲并返回 `None`，由调用方无感退回 Tier 1 / 全帧。
    fn try_tier2_direct_patch_frame(&mut self, dirty: DirtyFlags) -> Option<FrameReport> {
        let upload_prep_started = Instant::now();
        let scale = self.ctx.effective_scale();
        let high_contrast = self.ctx.theme == ThemeKind::HighContrast;
        let slots = self.retained_anim_slots.clone();
        let mut patched_ok = true;

        {
            let store = self.widget_state.borrow();
            for slot in &slots {
                let Some((_, widget)) = self.mounted_widgets.get(&slot.key) else {
                    patched_ok = false;
                    break;
                };
                let mut text_ctx = unbound_widgets::TextCtx {
                    engine: &mut self.text_engine,
                    cache: &mut self.glyph_cache,
                    atlas_clock: self.frame_count,
                    raster_scale: scale,
                    caret_blink_visible: true,
                };
                let raw_output = widget.emit_laid_out_erased(
                    slot.key,
                    slot.rect,
                    slot.control_state,
                    &store,
                    &mut text_ctx,
                );
                let mut output = layout_pending::apply_z_base(raw_output, slot.z_base);
                let transforms_len_before = self.collector.transforms.len();
                resolve_widget_output_icons(
                    &mut output,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    &mut self.collector.transforms,
                    Some((
                        slot.key,
                        &mut self.icon_motions,
                        None,
                        self.ctx.motion_policy,
                    )),
                    scale,
                    high_contrast,
                );
                if self.collector.transforms.len() != transforms_len_before
                    || !self.collector.patch_retained_slot(
                        slot.key,
                        slot.prim_range,
                        slot.payload_range,
                        slot.clip_idx,
                        slot.transform_idx,
                        slot.active_opacity,
                        slot.z_guard,
                        output,
                    )
                {
                    self.collector.transforms.truncate(transforms_len_before);
                    patched_ok = false;
                    break;
                }
            }
        }

        if !patched_ok {
            self.collector.primitives.clear();
            self.collector
                .primitives
                .extend_from_slice(&self.previous_primitives);
            self.collector.payloads.clear();
            self.collector
                .payloads
                .extend_from_slice(&self.previous_payloads);
            return None;
        }

        let aux_changed = self.collector.payloads != self.previous_payloads
            || self.collector.transforms != self.previous_transforms;
        let phys_vp = self.ctx.physical_viewport();
        let phys_w = phys_vp.x.max(1.0).round() as u32;
        let phys_h = phys_vp.y.max(1.0).round() as u32;
        let diff_with_damage = diff_primitives_with_damage(
            &self.previous_primitives,
            &self.collector.primitives,
            &self.previous_payloads,
            &self.collector.payloads,
            &self.previous_transforms,
            &self.collector.transforms,
            &self.collector.clips,
            false,
            scale,
            phys_w,
            phys_h,
        );
        let diff = diff_with_damage.diff;
        let damage_rect = diff_with_damage.damage;
        let bytes = diff.bytes(self.collector.primitives.len());

        for slot in &slots {
            self.previous_primitives[slot.prim_range.0..slot.prim_range.1]
                .copy_from_slice(&self.collector.primitives[slot.prim_range.0..slot.prim_range.1]);
            self.previous_payloads[slot.payload_range.0..slot.payload_range.1].copy_from_slice(
                &self.collector.payloads[slot.payload_range.0..slot.payload_range.1],
            );
        }

        let upload_prep_ms = upload_prep_started.elapsed().as_secs_f32() * 1000.0;
        self.last_frame_cpu_timing.view_ms = 0.0;
        self.last_frame_cpu_timing.layout_ms = 0.0;
        self.last_frame_cpu_timing.upload_ms = upload_prep_ms;
        self.last_layout_stats = LayoutStats::default();
        self.last_frame_ran_layout = false;

        self.diff = diff.clone();
        self.last_damage_rect = damage_rect;
        self.last_cpu_redraw_tier = CpuRedrawTier::Tier2DirectPatch;
        self.tier2_direct_patch_frames = self.tier2_direct_patch_frames.saturating_add(1);
        self.hit_router_skipped_frames = self.hit_router_skipped_frames.saturating_add(1);

        let video_surface_ops = self.asset_hub.drain_video_surface_ops(self.frame_count);
        let video_metrics = self.asset_hub.video_surface_metrics();
        let custom_viewports = self.custom_viewport_last_entries.clone();
        let active_custom_viewports = custom_viewports.len();
        let viewport_pass_dispatches =
            core::mem::take(&mut self.custom_viewport_pending_dispatches);
        let viewport_resize_count = core::mem::take(&mut self.custom_viewport_frame_resize_count);
        if viewport_resize_count > 0 || viewport_pass_dispatches > 0 {
            self.active_preview_custom_viewport_epoch =
                self.active_preview_custom_viewport_epoch.wrapping_add(1);
        }
        if self.asset_hub.finish_bc7_frame_lru() {
            self.dirty = self.dirty.merge(DirtyFlags::PAINT);
            self.only_builtin_anim_dirty = false;
        }
        if self.scene_revision == 0 || !matches!(diff, SceneDiff::Identical) || aux_changed {
            self.scene_revision = self.scene_revision.wrapping_add(1).max(1);
        }

        Some(FrameReport {
            diff,
            damage_rect,
            cpu_redraw_tier: CpuRedrawTier::Tier2DirectPatch,
            dirty,
            primitives: self.collector.primitives.len(),
            bytes,
            aux_changed,
            backdrops: self.backdrops.clone(),
            atlas_uploads: self.collect_atlas_uploads(),
            external_texture_ops: self.take_external_texture_ops_merged(),
            managed_external_texture_ops: self.take_managed_external_texture_ops_merged(),
            video_surface_ops,
            texture_blurs: self.last_texture_blurs.clone(),
            video_frame_upload_count: video_metrics.frame_upload_count,
            video_frame_dropped_count: video_metrics.frame_dropped_count,
            active_video_surfaces: video_metrics.active_surfaces,
            video_vram_bytes: video_metrics.vram_bytes,
            video_eviction_count: video_metrics.eviction_count,
            video_upload_tier: video_metrics.upload_tier,
            custom_viewports,
            active_custom_viewports,
            viewport_pass_dispatches,
            viewport_resize_count,
            bc7_active_pages: self.asset_hub.bc7_active_pages(),
            bc7_vram_bytes: self.asset_hub.bc7_vram_bytes(),
            bc7_uploads_this_frame: self.asset_hub.bc7_uploads_this_frame(),
            bc7_pending_uploads: self.asset_hub.bc7_pending_uploads(),
            bc7_eviction_count: self.asset_hub.bc7_eviction_count(),
            bc7_fallback_active: self.asset_hub.bc7_fallback_active(),
            bc7_ops: self.take_bc7_ops_merged(),
            tile_atlas_ops: self.take_tile_atlas_ops_merged(),
        })
    }

    /// 资产中心，用于提交图像与字体。
    #[must_use]
    pub fn asset_hub(&self) -> &AssetHub {
        &self.asset_hub
    }

    /// 可变访问资产中心。
    pub fn asset_hub_mut(&mut self) -> &mut AssetHub {
        &mut self.asset_hub
    }

    /// 返回当前挂载 GPU 物理设备的 8 字节 LUID（供外部显存同设备准入判定）。
    #[must_use]
    pub const fn gpu_device_luid(&self) -> Option<[u8; 8]> {
        self.asset_hub.gpu_device_luid()
    }

    /// 最近一帧的布局 world。
    #[must_use]
    pub fn world(&self) -> &UiWorld {
        &self.world
    }

    /// 返回本帧注册的全部虚拟视口逻辑滚动区域（按绘制顺序排列）。
    #[must_use]
    pub fn logical_viewports(&self) -> &[LogicalViewportArea] {
        &self.logical_viewports
    }

    /// 导出当前运行时所有 `ScrollPersistence::Persist` 区域、`UiStateScope::Persistent`
    /// 弹窗尺寸与排序布局的纯数据持久化快照（零磁盘 I/O）。
    #[must_use]
    pub fn export_persisted_ui_state(&self) -> PersistedUiStateSnapshot {
        let mut snapshot = self.scroll_persistence.export();
        let store = self.widget_state.borrow();
        snapshot.popup_sizes = store.popup_sizes().export_persisted();
        snapshot.reorder_layouts = store.reorder_layouts().export_persisted();
        snapshot.panel_stacks = store.panel_stacks().export_persisted();
        if !self.path_picker_persisted_history.is_empty()
            && let Ok(val) = serde_json::to_value(&self.path_picker_persisted_history)
        {
            snapshot
                .extensions
                .insert("path_picker_history".to_owned(), val);
        }
        snapshot
    }

    /// 将持久化快照水合至运行时：同步恢复持久化弹窗期望尺寸（过滤非法浮点与非正值）
    /// 与排序布局覆盖层（自动执行安全清洗、零脏标且不递增版本号，保留未挂载孤立键），
    /// 并为每个滚动语义键挂起 `ScrollRestoreTicket` 延迟恢复票据。
    pub fn hydrate_persisted_ui_state(&mut self, snapshot: PersistedUiStateSnapshot) {
        let now_ms = self.now_ms();
        {
            let mut store = self.widget_state.borrow_mut();
            store
                .popup_sizes_mut()
                .hydrate_persisted(&snapshot.popup_sizes);
            store
                .reorder_layouts_mut()
                .hydrate_persisted(&snapshot.reorder_layouts);
            store
                .panel_stacks_mut()
                .hydrate_persisted(&snapshot.panel_stacks);
        }
        if let Some(raw) = snapshot.extensions.get("path_picker_history")
            && let Ok(history_map) = serde_json::from_value::<
                std::collections::BTreeMap<unbound_widgets::PersistKey, Vec<String>>,
            >(raw.clone())
        {
            self.path_picker_persisted_history = history_map;
        }
        self.scroll_persistence.hydrate(snapshot, now_ms);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 查询是否存在尚未保存的 `UiStateScope::Persistent` 面板栈脏修改。
    #[must_use]
    pub fn is_panel_stack_persistent_dirty(&self) -> bool {
        self.widget_state
            .borrow()
            .panel_stacks()
            .is_persistent_dirty()
    }

    /// 取出并重置 `UiStateScope::Persistent` 面板栈脏标记。
    pub fn take_panel_stack_persistent_dirty(&mut self) -> bool {
        self.widget_state
            .borrow_mut()
            .panel_stacks_mut()
            .take_persistent_dirty()
    }

    /// 返回 `UiStateScope::Persistent` 面板栈单调递增的提交版本号。
    #[must_use]
    pub fn panel_stack_persistent_revision(&self) -> u64 {
        self.widget_state
            .borrow()
            .panel_stacks()
            .persistent_revision()
    }

    /// 取出指定面板栈最近一次激活的宿主自定义右键菜单项 `(target_panel_id, menu_item_id)`。
    pub fn take_panel_stack_host_menu_action(
        &mut self,
        stack_key: u64,
    ) -> Option<(String, String)> {
        self.widget_state
            .borrow_mut()
            .get_mut::<PanelStackRuntimeState>(stack_key)
            .and_then(|ps| ps.pending_host_menu_action.take())
    }

    /// 零脏标取消所有活跃面板栈的待决按下或活跃拖拽会话，并释放拖拽锁与边缘滚屏。
    pub(crate) fn cancel_active_panel_stack_drag(&mut self) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let mut any_cancelled = false;
        let mut was_dragging = false;
        {
            let mut store = self.widget_state.borrow_mut();
            let mut header_keys_to_clear = Vec::new();
            for stack_key in &active_keys {
                if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(*stack_key) {
                    if unbound_widgets::is_panel_stack_dragging(&ps.state) {
                        was_dragging = true;
                    }
                    if ps.state.cancel_drag() {
                        any_cancelled = true;
                        header_keys_to_clear.extend(ps.header_main_keys.keys().copied());
                    }
                }
            }
            for hk in header_keys_to_clear {
                if let Some(hst) = store.get_mut::<unbound_widgets::PanelStackHeaderState>(hk) {
                    *hst = unbound_widgets::PanelStackHeaderState::default();
                }
            }
        }
        if was_dragging {
            let _ = self.cancel_item_reorder();
            self.clear_edge_autoscroll();
        }
        any_cancelled
    }

    #[inline]
    fn panel_stack_now_ms(&self) -> u64 {
        (self.time.max(0.0) * 1000.0).round() as u64
    }

    pub(crate) fn drain_panel_stack_header_action(&mut self, header_key: u64) -> DirtyFlags {
        let action = {
            let mut store = self.widget_state.borrow_mut();
            store
                .get_mut::<unbound_widgets::PanelStackHeaderState>(header_key)
                .and_then(unbound_widgets::PanelStackHeaderState::take_action)
        };
        let Some(action) = action else {
            return DirtyFlags::NONE;
        };
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return DirtyFlags::NONE;
        }
        match action {
            unbound_widgets::PanelStackHeaderAction::CancelDrag => {
                if self.cancel_active_panel_stack_drag() {
                    self.force_rebuild = true;
                    return DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                return DirtyFlags::NONE;
            }
            unbound_widgets::PanelStackHeaderAction::OpenContextMenu(pos) => {
                let anchor = if pos == Vec2::ZERO {
                    self.widget_rect(header_key)
                        .map_or(pos, |r| Vec2::new(r.origin.x + 8.0, r.max().y))
                } else {
                    pos
                };
                if self.try_open_panel_stack_context_menu(header_key, anchor) {
                    return DirtyFlags::LAYOUT | DirtyFlags::PAINT;
                }
                return DirtyFlags::NONE;
            }
            _ => {}
        }

        let policy = self.ctx.motion_policy;
        let mut anim_stack: Option<u64> = None;
        let mut changed = false;
        let mut keep_focus_header = false;
        {
            let mut store = self.widget_state.borrow_mut();
            let mut committed_sync: Option<(u64, UiStateScope, PersistedPanelStackState)> = None;
            for stack_key in active_keys {
                if let Some(ps) = store.get_mut::<PanelStackRuntimeState>(stack_key)
                    && let Some(panel_id) = ps.header_main_keys.get(&header_key).cloned()
                {
                    let items = ps.items.clone();
                    let allow_reorder = ps.allow_reorder;
                    let labels = ps.labels.clone();
                    match action {
                        unbound_widgets::PanelStackHeaderAction::Toggle => {
                            changed = ps.state.toggle_panel(&panel_id, &items);
                        }
                        unbound_widgets::PanelStackHeaderAction::SoloOrInvert => {
                            changed = ps.state.solo_or_invert_toggle(&panel_id, &items);
                        }
                        unbound_widgets::PanelStackHeaderAction::Reorder(dir) => {
                            changed = ps.state.reorder_keyboard(
                                &panel_id,
                                dir,
                                allow_reorder,
                                &items,
                                &labels,
                            );
                            if changed {
                                keep_focus_header = true;
                            }
                        }
                        unbound_widgets::PanelStackHeaderAction::CancelDrag
                        | unbound_widgets::PanelStackHeaderAction::OpenContextMenu(_) => {}
                    }
                    if changed {
                        let anim_out = ps.state.tick_with_policy(0.0, policy, &items);
                        if anim_out.keep_animating {
                            anim_stack = Some(stack_key);
                        }
                    }
                    if let Some((scope, snap)) = ps.take_dirty_persisted() {
                        committed_sync = Some((stack_key, scope, snap));
                    }
                    break;
                }
            }
            if let Some((sk, scope, snap)) = committed_sync {
                let _ = store.panel_stacks_mut().set(sk, &scope, snap);
            }
        }
        if let Some(sk) = anim_stack {
            let mut anims = self.active_content_animations.borrow_mut();
            if !anims.panel_stacks.contains(&sk) {
                anims.panel_stacks.push(sk);
            }
            anims.has_continuous = true;
        }
        if keep_focus_header {
            self.ctx.request_focus = Some((header_key, FocusCause::Programmatic));
        }
        if changed {
            self.force_rebuild = true;
            DirtyFlags::LAYOUT | DirtyFlags::PAINT
        } else {
            DirtyFlags::NONE
        }
    }

    /// 释放指定作用域并级联清理 `WidgetStateStore` 冻结态及其关联的全部 `UiStateScope::Scoped` 弹窗尺寸。
    pub fn release_scope(&mut self, scope_id: u64) -> usize {
        let released = self.widget_state.borrow_mut().release_scope(scope_id);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        released
    }

    /// 查询当前是否正处于弹窗拖拽缩放会话中。
    #[must_use]
    pub const fn is_popup_resizing(&self) -> bool {
        self.popup_resize_session.is_dragging()
    }

    /// 查询指定弹窗节点当前是否正在拖拽缩放（可用于触发 ADR-0106 材质降级）。
    #[must_use]
    pub const fn is_popup_resizing_node(&self, popup_key: u64) -> bool {
        self.popup_resize_session.is_dragging_popup(popup_key)
    }

    /// 查询当前是否因弹窗拖拽缩放而抑制 `WindowCommand::SyncNativePopup` 原生弹出窗切换。
    #[must_use]
    pub const fn is_native_popup_sync_suppressed(&self) -> bool {
        self.popup_resize_session.suppresses_native_popup_sync()
    }

    /// 双击边缘或角点时复位弹窗默认尺寸（仅 `Persistent` 作用域实际移除记录时置持久化脏标）。
    pub fn reset_popup_size(
        &mut self,
        popup_key: u64,
        spec: &ResizableSpec,
    ) -> Option<PopupResizeReset> {
        let reset = {
            let mut store = self.widget_state.borrow_mut();
            self.popup_resize_session
                .double_click_reset(popup_key, spec, store.popup_sizes_mut())
        }?;
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        Some(reset)
    }

    /// 解析指定弹窗当帧应使用的逐轴期望尺寸（拖拽期间优先返回 Preview 尺寸，屏蔽外部覆盖）。
    #[must_use]
    pub fn resolve_popup_desired_size(
        &self,
        popup_key: u64,
        spec: &ResizableSpec,
    ) -> Option<AxisDesiredSize> {
        let store = self.widget_state.borrow();
        self.popup_resize_session
            .resolve_desired_size(popup_key, spec, store.popup_sizes())
    }

    /// 查询持久化弹窗尺寸是否存在尚未消费的变更脏标。
    #[must_use]
    pub fn is_persisted_popup_sizes_dirty(&self) -> bool {
        self.widget_state
            .borrow()
            .popup_sizes()
            .is_persistent_dirty()
    }

    /// 消费并返回持久化弹窗尺寸脏标（供宿主触发防抖落盘与跨窗同步）。
    #[must_use]
    pub fn take_persisted_popup_sizes_dirty(&mut self) -> bool {
        self.widget_state
            .borrow_mut()
            .popup_sizes_mut()
            .take_persistent_dirty()
    }

    /// 返回持久化弹窗尺寸单调递增版本号。
    #[must_use]
    pub fn persisted_popup_sizes_revision(&self) -> u64 {
        self.widget_state
            .borrow()
            .popup_sizes()
            .persistent_revision()
    }

    /// 解析指定控件当帧应渲染的排序布局（拖拽 Preview 期间优先返回瞬态预览，否则返回已提交状态）。
    #[must_use]
    pub fn resolve_reorder_layout(
        &self,
        widget_key: u64,
        scope: &UiStateScope,
    ) -> Option<PersistedReorderLayout> {
        self.widget_state
            .borrow()
            .reorder_layouts()
            .resolve(widget_key, scope)
            .cloned()
    }

    /// 更新指定控件的拖拽 Preview 排序布局（仅更新瞬态预览，不写作用域存储、不置脏标、不递增版本号）。
    pub fn set_reorder_layout_preview(&mut self, widget_key: u64, layout: PersistedReorderLayout) {
        self.widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .set_preview(widget_key, layout);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 取消指定控件当前进行中的拖拽 Preview 排序布局（例如按 `Esc` 中止拖拽，不置脏标、不递增版本号）。
    pub fn cancel_reorder_layout_preview(&mut self, widget_key: u64) -> bool {
        let canceled = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .cancel_preview(widget_key);
        if canceled {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        canceled
    }

    /// 将指定控件的拖拽 Preview 排序布局以默认清洗配置一次性提交至目标 `UiStateScope`。
    pub fn commit_reorder_layout_preview(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        self.commit_reorder_layout_preview_with_config(
            widget_key,
            scope,
            &SanitizeConfig::default(),
        )
    }

    /// 将指定控件的拖拽 Preview 排序布局按指定 [`SanitizeConfig`] 一次性提交至目标 `UiStateScope`。
    pub fn commit_reorder_layout_preview_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        config: &SanitizeConfig,
    ) -> bool {
        let changed = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .commit_preview_with_config(widget_key, scope, config);
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        changed
    }

    /// 以默认清洗配置直接提交排序布局（适用于键盘重排与右键菜单分组/分隔线 CRUD）。
    pub fn commit_reorder_layout(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
    ) -> bool {
        self.commit_reorder_layout_with_config(
            widget_key,
            scope,
            layout,
            &SanitizeConfig::default(),
        )
    }

    /// 按指定 [`SanitizeConfig`] 直接提交排序布局至目标 `UiStateScope`。
    pub fn commit_reorder_layout_with_config(
        &mut self,
        widget_key: u64,
        scope: &UiStateScope,
        layout: PersistedReorderLayout,
        config: &SanitizeConfig,
    ) -> bool {
        let changed = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .set_with_config(widget_key, scope, layout, config);
        if changed {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        changed
    }

    /// 恢复指定控件的默认排序布局（移除目标作用域中的覆盖层；仅 `Persistent` 实际移除时置脏标并递增版本号）。
    pub fn reset_reorder_layout(&mut self, widget_key: u64, scope: &UiStateScope) -> bool {
        let removed = self
            .widget_state
            .borrow_mut()
            .reorder_layouts_mut()
            .remove(widget_key, scope);
        if removed {
            self.force_rebuild = true;
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        removed
    }

    /// 查询持久化排序布局是否存在尚未消费的变更脏标（ADR-0125）。
    #[must_use]
    pub fn is_persisted_reorder_dirty(&self) -> bool {
        self.widget_state.borrow().is_persisted_reorder_dirty()
    }

    /// 消费并返回持久化排序布局脏标（供宿主触发防抖落盘与跨窗同步，ADR-0125）。
    #[must_use]
    pub fn take_persisted_reorder_dirty(&mut self) -> bool {
        self.widget_state
            .borrow_mut()
            .take_persisted_reorder_dirty()
    }

    /// 返回持久化排序布局单调递增版本号（ADR-0125）。
    #[must_use]
    pub fn persisted_reorder_revision(&self) -> u64 {
        self.widget_state.borrow().persisted_reorder_revision()
    }

    /// 返回当前窗口持有的拖拽会话仲裁类别。
    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.drag_arbitrator.active()
    }

    /// 零拷贝只读访问当前窗口单一事实源的全局拖拽状态快照。
    #[must_use]
    pub const fn global_drag_state(&self) -> &GlobalDragState {
        &self.global_drag_state
    }

    /// 将平台外部载荷与后台异步探盘快照组装为统一只读 [`DragPayloadSummary`]（零磁盘 I/O）。
    fn build_external_drag_payload_summary(
        payload: &unbound_platform::PlatformDragPayload,
        probe_snapshot: Option<&ExternalDragProbeSnapshot>,
        elevated_mode: bool,
    ) -> DragPayloadSummary {
        if elevated_mode {
            return DragPayloadSummary::new().with_elevated_mode(true);
        }
        let files: Vec<DragPathEntry> = payload
            .files
            .iter()
            .map(|path| {
                let kind = probe_snapshot.map_or(DragEntryKind::Unknown, |snap| snap.kind_of(path));
                DragPathEntry::new(path.clone(), kind)
            })
            .collect();
        let probe_pending =
            !payload.files.is_empty() && !probe_snapshot.is_some_and(|snap| snap.completed);
        let has_text = payload.text.is_some();
        let has_url = payload.url.is_some();
        let has_image = payload.image.is_some();
        let has_virtual_files = !payload.virtual_files.is_empty();
        let mut mime_types = Vec::new();
        if let Some(img) = payload.image.as_ref()
            && !img.mime.trim().is_empty()
        {
            mime_types.push(img.mime.clone());
        }
        for vf in &payload.virtual_files {
            if let Some(mime) = vf.mime.as_deref().map(str::trim).filter(|m| !m.is_empty())
                && !mime_types
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(mime))
            {
                mime_types.push(mime.to_owned());
            }
        }
        let total_count = if !files.is_empty() {
            files.len()
        } else if !payload.virtual_files.is_empty() {
            payload.virtual_files.len()
        } else if has_text || has_url || has_image {
            1
        } else {
            0
        };
        let primary_label = probe_snapshot
            .and_then(|snap| snap.primary_name.clone())
            .or_else(|| {
                payload
                    .files
                    .first()
                    .and_then(|path| extract_path_display_name(path))
            })
            .or_else(|| payload.virtual_files.first().map(|vf| vf.file_name.clone()))
            .or_else(|| payload.url.as_deref().map(extract_url_summary))
            .or_else(|| {
                payload
                    .text
                    .as_deref()
                    .and_then(|t| t.lines().next())
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
            });
        DragPayloadSummary {
            total_count,
            files,
            probe_pending,
            elevated_mode: false,
            has_text,
            has_url,
            has_image,
            has_virtual_files,
            mime_types,
            custom_namespaces: Vec::new(),
            custom_type_ids: Vec::new(),
            primary_label,
        }
    }

    /// 递增全局拖拽世代号、同步至 `AppContext` 并立即标脏请求首帧重建与重绘。
    fn bump_global_drag_generation(&mut self) {
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.ctx.global_drag_state = self.global_drag_state.clone();
        self.ctx.active_drag_kind = self.global_drag_state.kind;
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 将后台异步探盘完成结果原地回填至 [`Self::global_drag_state`]，仅当实际发生变化时递增世代号并请求重绘。
    fn backfill_external_probe_into_global_drag_state(
        &mut self,
        snapshot: &ExternalDragProbeSnapshot,
    ) -> bool {
        if !self.global_drag_state.is_external_drag() {
            return false;
        }
        let Some(summary) = self.global_drag_state.payload.as_mut() else {
            return false;
        };
        let mut changed = summary.probe_pending;
        summary.probe_pending = false;
        for entry in &mut summary.files {
            let resolved_kind = snapshot.kind_of(&entry.path);
            if entry.kind != resolved_kind {
                entry.kind = resolved_kind;
                if resolved_kind == DragEntryKind::Directory {
                    entry.extension = None;
                }
                changed = true;
            }
        }
        if summary.primary_label.is_none() && snapshot.primary_name.is_some() {
            summary.primary_label = snapshot.primary_name.clone();
            changed = true;
        }
        if changed {
            if let Some(hovered_root) = self.global_drag_state.hovered_target
                && let Some(target) = self
                    .path_picker_drop_targets
                    .iter()
                    .find(|t| t.root_key == hovered_root && !t.blocked_by_modal)
                && let Some(summary) = self.global_drag_state.payload.as_ref()
            {
                let eval = crate::path_picker_drop::evaluate_path_picker_drop_summary(
                    target.mode,
                    &target.accept_extensions,
                    summary,
                );
                self.path_picker_drop_targets_handle.update_hover_state(
                    Some(hovered_root),
                    Some(eval.drop_effect()),
                    eval.rejection().cloned(),
                    true,
                );
            }
            self.bump_global_drag_generation();
        }
        changed
    }

    /// 将 OS 外部拖入状态汇流写入单一 [`Self::global_drag_state`]，状态变化时递增世代号并标脏。
    fn update_external_global_drag_state(
        &mut self,
        summary: DragPayloadSummary,
        cursor: Option<Vec2>,
        effect: DropEffect,
        hovered_target: Option<u64>,
    ) -> bool {
        let external_kind = ActiveDragKind::DataDrag {
            source_window: None,
            is_external: true,
        };
        if self.drag_arbitrator.active() != external_kind
            && self.drag_arbitrator.try_begin(external_kind).is_err()
        {
            return false;
        }
        let now_ms = self.now_ms();
        let pos_f64 = cursor.map_or([0.0, 0.0], |p| [f64::from(p.x), f64::from(p.y)]);
        if self.drag_guard.phase() == DragGuardPhase::Idle {
            let _ = self.drag_guard.begin_external_inbound(pos_f64, now_ms);
        } else if cursor.is_some() {
            let _ = self.drag_guard.on_pointer_move(pos_f64, now_ms);
        }
        let next_guard_phase = self.drag_guard.phase();
        let next_cursor = cursor.map(|p| [p.x, p.y]);
        let semantic_changed = self.global_drag_state.kind != external_kind
            || self.global_drag_state.payload.as_ref() != Some(&summary)
            || self.global_drag_state.effect != effect
            || self.global_drag_state.guard_phase != next_guard_phase
            || self.global_drag_state.hovered_target != hovered_target;
        self.global_drag_state.kind = external_kind;
        self.global_drag_state.payload = Some(summary);
        self.global_drag_state.cursor = next_cursor;
        self.global_drag_state.effect = effect;
        self.global_drag_state.guard_phase = next_guard_phase;
        self.global_drag_state.hovered_target = hovered_target;
        if semantic_changed {
            self.bump_global_drag_generation();
        } else {
            self.ctx.global_drag_state.cursor = next_cursor;
        }
        semantic_changed
    }

    /// 若全局拖拽状态非空闲则复位为空闲态并单调递增世代号请求重绘。
    fn clear_global_drag_state_if_active(&mut self) -> bool {
        let was_active = self.global_drag_state.is_active()
            || self.global_drag_state.payload.is_some()
            || self.global_drag_state.hovered_target.is_some()
            || self.global_drag_state.guard_phase != DragGuardPhase::Idle;
        self.global_drag_state.kind = self.drag_arbitrator.active();
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = DropEffect::None;
        self.global_drag_state.guard_phase = self.drag_guard.phase();
        self.global_drag_state.hovered_target = None;
        if was_active {
            self.bump_global_drag_generation();
        } else {
            self.ctx.global_drag_state = self.global_drag_state.clone();
            self.ctx.active_drag_kind = self.global_drag_state.kind;
        }
        was_active
    }

    /// 同步非数据类拖拽（框选/重排等）的仲裁器状态到 [`Self::global_drag_state`]。
    fn sync_non_data_global_drag_kind(&mut self) {
        let current = self.drag_arbitrator.active();
        if self.global_drag_state.kind != current {
            self.global_drag_state.kind = current;
            if !current.is_data_drag() {
                self.global_drag_state.payload = None;
                self.global_drag_state.hovered_target = None;
                self.global_drag_state.effect = DropEffect::None;
            }
            self.global_drag_state.guard_phase = self.drag_guard.phase();
            self.bump_global_drag_generation();
        } else {
            self.ctx.active_drag_kind = current;
            self.ctx.global_drag_state = self.global_drag_state.clone();
        }
    }

    /// 开启进程内数据拖拽会话（同步驱动 `DragSessionArbitrator`、`DragGuardSession` 与 `GlobalDragState`）。
    pub fn begin_data_drag(&mut self, summary: DragPayloadSummary) -> Result<(), DragConflict> {
        let cursor = Some(self.ctx.pointer);
        self.begin_data_drag_internal(summary, cursor, DropEffect::Copy)
    }

    /// 将 `PathPickerDropEvaluation` 转为 `DragGuardSession` 使用的 `DropResponse`（分级固定为 `Reversible`）。
    fn path_picker_drop_response(
        target: &PathPickerDropTargetInfo,
        eval: &PathPickerDropEvaluation,
    ) -> DropResponse {
        match eval {
            PathPickerDropEvaluation::Accept(_) | PathPickerDropEvaluation::OptimisticAccept(_) => {
                DropResponse::Accept {
                    effect: DropEffect::Copy,
                    target_label: String::new(),
                    highlight_rect: Some([
                        target.rect.origin.x,
                        target.rect.origin.y,
                        target.rect.size.x,
                        target.rect.size.y,
                    ]),
                    safety: DropSafetyClass::Reversible,
                }
            }
            PathPickerDropEvaluation::Reject(reason) => DropResponse::Reject {
                reason: target.labels.format_drop_rejection(target.mode, reason),
            },
        }
    }

    /// 同步进程内数据拖拽的悬停目标至 `DragGuardSession` 与只读 `PathPickerDropTargetsHandle`。
    fn sync_in_app_data_drag_hover(&mut self, pos: Vec2, now_ms: u64) -> Option<u64> {
        let hit_target = self.hit_test_path_picker_drop_target(pos).cloned();
        if let Some(target) = hit_target
            && let Some(summary) = self.global_drag_state.payload.as_ref()
        {
            let eval = crate::path_picker_drop::evaluate_path_picker_drop_summary(
                target.mode,
                &target.accept_extensions,
                summary,
            );
            let response = Self::path_picker_drop_response(&target, &eval);
            self.drag_guard.update_hover(
                Some(DropTargetId::new(target.root_key)),
                &response,
                now_ms,
            );
            self.path_picker_drop_targets_handle.update_hover_state(
                Some(target.root_key),
                Some(eval.drop_effect()),
                eval.rejection().cloned(),
                true,
            );
            Some(target.root_key)
        } else {
            self.drag_guard
                .update_hover(None, &DropResponse::Ignore, now_ms);
            self.path_picker_drop_targets_handle
                .update_hover_state(None, None, None, false);
            None
        }
    }

    /// 进程内数据拖拽松手闭环：命中 `PathPicker` 时统一经 `DragGuardSession::evaluate_release`
    /// 签发 `DropCommitGrant` 后调用 `apply_path_picker_drop(&grant, ...)`，返回 `consumed_by_widget`。
    fn finish_in_app_data_drag_release(&mut self, release_pos: Vec2) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        let kind = self.global_drag_state.kind;
        let summary = self.global_drag_state.payload.clone();
        let now_ms = self.now_ms();
        let hit_target = self.hit_test_path_picker_drop_target(release_pos).cloned();
        let mut consumed_by_widget = false;

        if let (Some(target), Some(summary)) = (hit_target, summary) {
            let eval = crate::path_picker_drop::evaluate_path_picker_drop_summary(
                target.mode,
                &target.accept_extensions,
                &summary,
            );
            let response = Self::path_picker_drop_response(&target, &eval);
            let verdict = self.drag_guard.evaluate_release(
                [f64::from(release_pos.x), f64::from(release_pos.y)],
                Some(DropTargetId::new(target.root_key)),
                &response,
                now_ms,
            );
            match (verdict, eval) {
                (
                    DropCommitVerdict::Commit(grant),
                    PathPickerDropEvaluation::Accept(path)
                    | PathPickerDropEvaluation::OptimisticAccept(path),
                ) => {
                    if self.apply_path_picker_drop(&grant, target.root_key, target.input_key, &path)
                    {
                        consumed_by_widget = true;
                    }
                }
                (
                    DropCommitVerdict::Cancel(
                        unbound_workspace::DragGuardCancelReason::TargetRejected,
                    ),
                    PathPickerDropEvaluation::Reject(reason),
                ) => {
                    let message = target.labels.format_drop_rejection(target.mode, &reason);
                    self.last_path_picker_drop_outcome = Some(PathPickerDropOutcome::Rejected {
                        root_key: target.root_key,
                        reason,
                        message,
                    });
                    consumed_by_widget = true;
                }
                (DropCommitVerdict::Cancel(_), _) | (DropCommitVerdict::Commit(_), _) => {
                    // `Arming` 快甩、回原点松手或停留不足：由 `DragGuardSession` 安全拦截并静默复位。
                }
            }
        } else if self.drag_guard.phase() != DragGuardPhase::Idle {
            let _ = self.drag_guard.cancel();
        }

        let _ = self.drag_arbitrator.end(kind);
        self.set_last_drag_consumed_by_widget(consumed_by_widget);
        self.path_picker_drop_targets_handle.update_hover_state(
            None,
            None,
            None,
            consumed_by_widget,
        );
        self.clear_global_drag_state_if_active();
        consumed_by_widget
    }

    fn begin_data_drag_internal(
        &mut self,
        summary: DragPayloadSummary,
        cursor: Option<Vec2>,
        effect: DropEffect,
    ) -> Result<(), DragConflict> {
        let kind = ActiveDragKind::DataDrag {
            source_window: Some(unbound_workspace::WindowId::new(0)),
            is_external: false,
        };
        self.drag_arbitrator.try_begin(kind)?;
        self.exit_auto_scroll();
        self.set_last_drag_consumed_by_widget(false);
        let now_ms = self.now_ms();
        let origin = cursor.map_or(
            [f64::from(self.ctx.pointer.x), f64::from(self.ctx.pointer.y)],
            |p| [f64::from(p.x), f64::from(p.y)],
        );
        if self.drag_guard.phase() == DragGuardPhase::Idle {
            let _ = self.drag_guard.begin_pointer_down(
                DragGuardProfile::DataPayload,
                origin,
                now_ms,
                1,
                None,
                None,
            );
        }
        self.global_drag_state.kind = kind;
        self.global_drag_state.payload = Some(summary);
        self.global_drag_state.cursor = cursor.map(|p| [p.x, p.y]);
        self.global_drag_state.effect = effect;
        let hovered_target = cursor.and_then(|pos| self.sync_in_app_data_drag_hover(pos, now_ms));
        self.global_drag_state.guard_phase = self.drag_guard.phase();
        self.global_drag_state.hovered_target = hovered_target;
        self.bump_global_drag_generation();
        Ok(())
    }

    /// 更新当前活跃进程内数据拖拽的载荷摘要、光标位置或投放效果，并递增世代号请求重绘。
    pub fn update_data_drag(
        &mut self,
        summary: Option<DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<DropEffect>,
    ) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        let now_ms = self.now_ms();
        if let Some(pos) = cursor {
            let _ = self
                .drag_guard
                .on_pointer_move([f64::from(pos.x), f64::from(pos.y)], now_ms);
            self.global_drag_state.cursor = Some([pos.x, pos.y]);
        } else {
            let _ = self.drag_guard.tick(now_ms);
        }
        if let Some(next_summary) = summary {
            self.global_drag_state.payload = Some(next_summary);
        }
        if let Some(next_effect) = effect {
            self.global_drag_state.effect = next_effect;
        }
        let effective_cursor =
            cursor.or_else(|| self.global_drag_state.cursor.map(|[x, y]| Vec2::new(x, y)));
        let hovered_target =
            effective_cursor.and_then(|pos| self.sync_in_app_data_drag_hover(pos, now_ms));
        self.global_drag_state.guard_phase = self.drag_guard.phase();
        self.global_drag_state.hovered_target = hovered_target;
        self.bump_global_drag_generation();
        true
    }

    /// 正常结束当前活跃的进程内数据拖拽会话（若命中可见 `PathPicker` 则经 `DragGuardSession` 闭环投放），并递增世代号请求重绘。
    pub fn end_data_drag(&mut self) -> bool {
        self.end_data_drag_with_consumption().0
    }

    /// 正常结束当前活跃的进程内数据拖拽会话，同时返回 `(ended, consumed_by_widget)` 防止底层容器重复消费。
    pub fn end_data_drag_with_consumption(&mut self) -> (bool, bool) {
        if !self.global_drag_state.is_in_app_data_drag() {
            return (false, false);
        }
        let release_pos = self
            .global_drag_state
            .cursor
            .map(|[x, y]| Vec2::new(x, y))
            .unwrap_or(self.ctx.pointer);
        let consumed = self.finish_in_app_data_drag_release(release_pos);
        (true, consumed)
    }

    /// 开启工作区结构拖拽会话（`TabDrag` / `WindowDrag` / `SplitResizeDrag`）并同步至 [`GlobalDragState`]（非数据投放区保持静默）。
    pub fn begin_workspace_drag(&mut self, kind: ActiveDragKind) -> Result<(), DragConflict> {
        if !kind.is_workspace_drag() {
            return Err(DragConflict {
                active: self.drag_arbitrator.active(),
                requested: kind,
            });
        }
        self.drag_arbitrator.try_begin(kind)?;
        self.exit_auto_scroll();
        self.managed_external_drag_hud = None;
        self.path_picker_drop_targets_handle.clear_hover_state();
        self.sync_non_data_global_drag_kind();
        Ok(())
    }

    /// 结束与 `kind` 匹配的工作区结构拖拽会话并同步至 [`GlobalDragState`]。
    pub fn end_workspace_drag(&mut self, kind: ActiveDragKind) -> bool {
        if !kind.is_workspace_drag() {
            return false;
        }
        let ended = self.drag_arbitrator.end(kind);
        self.sync_non_data_global_drag_kind();
        ended
    }

    /// 取消当前活跃的数据拖拽会话（兼容进程内与 OS 外部拖入），并递增世代号请求重绘。
    pub fn cancel_data_drag(&mut self) -> bool {
        if !self.global_drag_state.is_data_drag() {
            return false;
        }
        if self.global_drag_state.is_external_drag() {
            let _ = self.cancel_external_drag_session();
            return true;
        }
        let _ = self
            .drag_guard
            .cancel_with_arbitrator(&mut self.drag_arbitrator);
        self.clear_edge_autoscroll();
        self.clear_global_drag_state_if_active();
        true
    }

    /// 只读访问窗口级拖拽互斥仲裁器。
    #[must_use]
    pub const fn drag_arbitrator(&self) -> &DragSessionArbitrator {
        &self.drag_arbitrator
    }

    /// 只读访问窗口级防误触拖拽守卫状态机。
    #[must_use]
    pub const fn drag_guard(&self) -> &unbound_workspace::DragGuardSession {
        &self.drag_guard
    }

    /// 可变访问窗口级防误触拖拽守卫状态机。
    pub fn drag_guard_mut(&mut self) -> &mut unbound_workspace::DragGuardSession {
        &mut self.drag_guard
    }

    /// 返回运行时当前生效的框架级防误触拖拽守卫配置。
    #[must_use]
    pub const fn drag_guard_config(&self) -> unbound_workspace::DragGuardConfig {
        self.ctx.drag_guard_config
    }

    /// 运行期更新窗口级防误触拖拽守卫配置（自动强制执行安全下限钳制，并同步至 [`AppContext`]）。
    pub fn set_drag_guard_config(&mut self, config: unbound_workspace::DragGuardConfig) {
        let sanitized = config.sanitized();
        self.ctx.drag_guard_config = sanitized;
        let _ = self.ctx.take_pending_drag_guard_config();
        self.drag_guard.set_config(sanitized);
    }

    /// 原子取消当前活跃拖拽会话（清空 `DragGuardSession`、`DragSessionArbitrator`、边缘滚动与指针捕获）。
    pub fn cancel_active_drag_session(&mut self) -> ActiveDragKind {
        let prev = self
            .drag_guard
            .cancel_with_arbitrator(&mut self.drag_arbitrator);
        self.clear_edge_autoscroll();
        self.clear_global_drag_state_if_active();
        self.ctx.marquee_drag_request = None;
        self.ctx.item_reorder_drag_request = None;
        self.ctx.data_drag_requests.clear();
        let _ = self.cancel_pointer();
        prev
    }

    /// 查询指定节点键是否挂载为 `SplitPane` 或 `SplitterBar` 状态。
    fn is_split_widget_key(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        store.get::<unbound_widgets::SplitPaneState>(key).is_some()
            || store
                .get::<unbound_widgets::SplitterBarState>(key)
                .is_some()
    }

    /// 查询指定节点键对应的 `SplitPane` 或 `SplitterBar` 是否处于拖拽态。
    fn is_split_widget_dragging(&self, key: u64) -> bool {
        let store = self.widget_state.borrow();
        store
            .get::<unbound_widgets::SplitPaneState>(key)
            .is_some_and(|st| st.dragging)
            || store
                .get::<unbound_widgets::SplitterBarState>(key)
                .is_some_and(|st| st.dragging)
    }

    /// 清理指定节点键对应的 `SplitPane` 或 `SplitterBar` 拖拽态；若发生状态清理则返回 `true`。
    fn clear_split_widget_drag(&mut self, key: u64) -> bool {
        let mut store = self.widget_state.borrow_mut();
        let mut cleared = false;
        if let Some(st) = store.get_mut::<unbound_widgets::SplitPaneState>(key)
            && st.dragging
        {
            st.end_drag();
            cleared = true;
        }
        if let Some(st) = store.get_mut::<unbound_widgets::SplitterBarState>(key)
            && (st.dragging || st.snapped || st.drag_origin.is_some())
        {
            st.dragging = false;
            st.snapped = false;
            st.drag_origin = None;
            cleared = true;
        }
        cleared
    }

    /// 查询当前是否处于 `SplitPane` 或 `SplitterBar` 拖拽会话中（供下游宿主在拖拽期暂停远端状态水合）。
    #[must_use]
    pub fn is_split_dragging(&self) -> bool {
        if self.active_split_drag.is_some() {
            return true;
        }
        self.pointer_gesture_absorption
            .active_widget_owner()
            .is_some_and(|owner_key| self.is_split_widget_dragging(owner_key))
    }

    /// 开启 `ActiveDragKind::MarqueeSelect` 框选拖拽会话锁（同时退出活跃的中键自动滚动）。
    pub fn begin_marquee_select(&mut self, region_id: u64) -> Result<(), DragConflict> {
        self.drag_arbitrator
            .begin_marquee_select(unbound_workspace::WindowId::new(0), region_id)?;
        self.exit_auto_scroll();
        self.sync_non_data_global_drag_kind();
        self.ctx.marquee_drag_request = None;
        Ok(())
    }

    /// 正常提交结束与 `region_id` 匹配的框选拖拽会话锁。
    pub fn finish_marquee_select(&mut self, region_id: u64) -> bool {
        let ended = self
            .drag_arbitrator
            .finish_marquee_select(unbound_workspace::WindowId::new(0), region_id);
        self.sync_non_data_global_drag_kind();
        self.ctx.marquee_drag_request = None;
        ended
    }

    /// 取消当前活跃的框选拖拽会话锁并清除边缘自动滚动租约。
    pub fn cancel_marquee_select(&mut self) -> bool {
        let cancelled = self.drag_arbitrator.cancel_marquee_select();
        if cancelled {
            self.clear_edge_autoscroll();
        }
        self.sync_non_data_global_drag_kind();
        self.ctx.marquee_drag_request = None;
        cancelled
    }

    /// 开启 `ActiveDragKind::ItemReorder` 可重排卡片拖拽会话锁（同时退出活跃的中键自动滚动）。
    pub fn begin_item_reorder(&mut self, list_id: u64, item_id: u64) -> Result<(), DragConflict> {
        self.drag_arbitrator.begin_item_reorder(
            unbound_workspace::WindowId::new(0),
            list_id,
            item_id,
        )?;
        self.exit_auto_scroll();
        self.sync_non_data_global_drag_kind();
        self.ctx.item_reorder_drag_request = None;
        Ok(())
    }

    /// 正常提交结束与 `(list_id, item_id)` 匹配的可重排卡片拖拽会话锁。
    pub fn finish_item_reorder(&mut self, list_id: u64, item_id: u64) -> bool {
        let ended = self.drag_arbitrator.finish_item_reorder(
            unbound_workspace::WindowId::new(0),
            list_id,
            item_id,
        );
        self.sync_non_data_global_drag_kind();
        self.ctx.item_reorder_drag_request = None;
        ended
    }

    /// 取消当前活跃的可重排卡片拖拽会话锁并清除边缘自动滚动租约。
    pub fn cancel_item_reorder(&mut self) -> bool {
        let cancelled = self.drag_arbitrator.cancel_item_reorder();
        if cancelled {
            self.clear_edge_autoscroll();
        }
        self.sync_non_data_global_drag_kind();
        self.ctx.item_reorder_drag_request = None;
        cancelled
    }

    fn sync_marquee_drag_request(&mut self) {
        if let Some(req) = self.ctx.marquee_drag_request.take() {
            match req {
                MarqueeDragRequest::Begin(region_id) => {
                    let _ = self.begin_marquee_select(region_id);
                }
                MarqueeDragRequest::Finish(region_id) => {
                    let _ = self.finish_marquee_select(region_id);
                }
                MarqueeDragRequest::Cancel => {
                    let _ = self.cancel_marquee_select();
                }
            }
        }
        if let Some(req) = self.ctx.item_reorder_drag_request.take() {
            match req {
                ItemReorderDragRequest::Begin { list_id, item_id } => {
                    let _ = self.begin_item_reorder(list_id, item_id);
                }
                ItemReorderDragRequest::Finish { list_id, item_id } => {
                    let _ = self.finish_item_reorder(list_id, item_id);
                }
                ItemReorderDragRequest::Cancel => {
                    let _ = self.cancel_item_reorder();
                }
            }
        }
        if !self.ctx.data_drag_requests.is_empty() {
            let reqs = core::mem::take(&mut self.ctx.data_drag_requests);
            for req in reqs {
                match req {
                    DataDragRequest::Begin {
                        summary,
                        cursor,
                        effect,
                    } => {
                        let _ = self.begin_data_drag_internal(summary, cursor, effect);
                    }
                    DataDragRequest::Update {
                        summary,
                        cursor,
                        effect,
                    } => {
                        let _ = self.update_data_drag(summary, cursor, effect);
                    }
                    DataDragRequest::End => {
                        let _ = self.end_data_drag();
                    }
                    DataDragRequest::Cancel => {
                        let _ = self.cancel_data_drag();
                    }
                }
            }
        }
        self.ctx.active_drag_kind = self.drag_arbitrator.active();
        self.ctx.global_drag_state = self.global_drag_state.clone();
    }

    /// 借用路由状态，供测试与调试检查命中区域。
    #[must_use]
    pub fn router(&self) -> &Router {
        &self.router
    }

    /// 请求平台启动 Win32 OLE 向外文件拖出操作。
    pub fn request_external_file_drag(
        &mut self,
        request: unbound_platform::OutboundFileDragRequest,
    ) {
        self.window_commands
            .push(WindowCommand::BeginExternalFileDrag(request));
    }

    /// 请求平台启动支持多形态载荷与 30ms 外部目标反馈探测的原生外拖操作。
    pub fn request_external_drag(&mut self, request: unbound_platform::OutboundDragRequest) {
        self.window_commands
            .push(WindowCommand::BeginExternalDrag(request));
    }

    /// 动态更新窗口运行器的自适应帧节流策略。
    pub fn set_throttle_policy(&mut self, policy: unbound_platform::RenderThrottlePolicy) {
        self.window_commands
            .push(WindowCommand::SetThrottlePolicy(policy));
    }

    /// 请求应用框架无条件关闭全部窗口并有序退出整个进程（跳过所有窗口的 [`WindowClosePolicy`] 与 `HideToTray`）。
    pub fn exit_app(&mut self) {
        self.window_commands.push(WindowCommand::ExitApp);
    }

    /// 向应用触发一次性进程退出前同步清理钩子 [`Application::on_app_exit`]（幂等防重入）。
    ///
    /// 首次调用时先置位幂等标志，随后执行 `self.app.on_app_exit(&mut self.state, &mut self.ctx)`，
    /// 并在钩子返回后排空并忽略期间新推入的任何 [`WindowCommand`]；重复调用为空操作。
    pub fn invoke_on_app_exit(&mut self) {
        if self.app_exit_invoked {
            return;
        }
        self.app_exit_invoked = true;
        self.app.on_app_exit(&mut self.state, &mut self.ctx);
        self.ctx.pending_window_commands.clear();
        self.window_commands.clear();
    }

    /// 请求在运行期热更新指定浮窗策略（不销毁重建窗口）。
    pub fn update_floating_policy(
        &mut self,
        id: unbound_platform::WindowId,
        policy: unbound_platform::FloatingWindowPolicy,
    ) {
        self.window_commands
            .push(WindowCommand::UpdateFloatingPolicy { id, policy });
    }

    /// Requests toggling runtime always-on-top for the current window (standard or floating).
    pub fn set_always_on_top(&mut self, topmost: bool) {
        self.window_commands
            .push(WindowCommand::SetAlwaysOnTop(topmost));
    }

    /// 同步当前原生顶层窗口句柄至只读 [`AppContext::native_hwnd`]（非 Windows 传入 `None`）。
    pub fn set_native_hwnd(&mut self, hwnd: Option<isize>) {
        self.ctx.native_hwnd = hwnd.filter(|&h| h != 0);
    }

    /// 返回宿主窗口在非最大化普通状态下的外框矩形。
    #[must_use]
    pub const fn normal_bounds(&self) -> Option<unbound_platform::ScreenRect> {
        self.ctx.normal_bounds()
    }

    /// 返回当前是否处于文本编辑激活态（转发自 [`AppContext::is_text_input_active`]）。
    #[must_use]
    pub const fn is_text_input_active(&self) -> bool {
        self.ctx.is_text_input_active()
    }

    /// 读取指定 `TextInputDesc` 或 `SearchBoxDesc` 控件键当前的文本内容。
    #[must_use]
    pub fn text_input_value(&self, key: u64) -> Option<String> {
        self.ctx.text_input_value(key)
    }

    /// 写入指定 `TextInputDesc` 或 `SearchBoxDesc` 控件键的文本内容。
    pub fn set_text_input_value(&mut self, key: u64, text: impl Into<String>) {
        self.ctx.set_text_input_value(key, text);
    }

    /// Returns the host window outer top-left position in physical screen coordinates.
    #[must_use]
    pub const fn outer_position(&self) -> (i32, i32) {
        self.ctx.outer_position()
    }

    /// Returns the host window outer frame bounds in physical screen coordinates.
    #[must_use]
    pub const fn outer_bounds(&self) -> unbound_platform::ScreenRect {
        self.ctx.outer_bounds()
    }

    /// 设置当前窗口是否显式允许作为跨窗停靠拖拽的落点目标（默认 `true`）。
    pub fn set_dock_drop_enabled(&mut self, enabled: bool) {
        self.ctx.set_dock_drop_enabled(enabled);
    }

    /// 返回当前窗口是否显式允许作为跨窗停靠拖拽的落点目标（默认 `true`）。
    #[must_use]
    pub const fn dock_drop_enabled(&self) -> bool {
        self.ctx.dock_drop_enabled()
    }

    /// Queues a command to show, move, or hide the cross-screen drag proxy ghost window.
    pub fn sync_drag_proxy_ghost(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
    ) {
        self.window_commands
            .push(WindowCommand::SyncDragProxyGhost {
                title: title.into(),
                screen_rect,
                visible,
            });
    }

    /// Queues a command to show, move, or update the transparent `DragProxy` window
    /// with a full composite payload (preview snapshot/texture, multi-select count badge, and `DragFeedbackHud`).
    pub fn sync_drag_proxy_composite(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
        content: DragProxyContent,
    ) {
        self.window_commands
            .push(WindowCommand::SyncDragProxyComposite {
                title: title.into(),
                screen_rect,
                visible,
                content,
            });
    }

    /// Convenience helper that drives the transparent `DragProxy` window with a standalone `DragFeedbackHud`.
    pub fn sync_drag_proxy_hud(
        &mut self,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
        hud_spec: unbound_widgets::DragFeedbackHudSpec,
    ) {
        let title = unbound_widgets::build_drag_hud_layout(&hud_spec).primary_label;
        self.sync_drag_proxy_composite(
            title,
            screen_rect,
            visible,
            DragProxyContent::hud_only(hud_spec),
        );
    }

    /// Sets or clears the built-in composite payload rendered when this runtime hosts a `DragProxy` ghost window.
    pub fn set_drag_proxy_content(&mut self, content: Option<DragProxyContent>) {
        self.drag_proxy_content = content;
        self.force_rebuild = true;
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// Returns the active built-in `DragProxy` composite payload on this runtime, if any.
    #[must_use]
    pub fn drag_proxy_content(&self) -> Option<&DragProxyContent> {
        self.drag_proxy_content.as_ref()
    }

    /// 通过标准 `UiWidget`（携带真实 `TextCtx`）在透明代理窗内构建复合预览、多选角标与 `DragFeedbackHud`。
    fn emit_drag_proxy_view(view: &mut ViewBuilder<'_>, viewport: Vec2, content: DragProxyContent) {
        const DRAG_PROXY_ROOT_KEY: u64 = 0xD2A6_9001_0000_0001;
        const DRAG_PROXY_WIDGET_KEY: u64 = 0xD2A6_9001_0000_0002;
        // 拖拽幽灵代理归属 `LayerTier::TopMost` 顶层非阻塞反馈带（ADR-0060）。
        const DRAG_PROXY_Z_BASE: u16 = LayerTier::TOP_MOST_BASE;

        let vp_w = viewport.x.max(1.0);
        let vp_h = viewport.y.max(1.0);
        let z_saved = core::mem::replace(&mut view.z_base, DRAG_PROXY_Z_BASE);
        view.scope(DRAG_PROXY_ROOT_KEY, |ui| {
            let has_preview = content.preview_snapshot.is_some()
                || content.preview_texture_slot.is_some()
                || (content.preview_size.x > 0.5 && content.preview_size.y > 0.5);

            if !has_preview && content.total_count <= 1 && content.layout.is_none() {
                // 使用视口上限约束与控件真实 CJK 固有高度协同布局，消除静态 preferred_size.y 硬钳制，
                // 在高度受限时由 DragFeedbackHudWidget 内逐级折叠次要行避免 CJK 底部裁切。
                let mut hud_desc = RawNodeDesc::container()
                    .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                        DRAG_PROXY_Z_BASE,
                    )))
                    .flags(NodeFlags::POINTER_THROUGH);
                hud_desc.max_width = unbound_abi::Dim::px(vp_w);
                hud_desc.max_height = unbound_abi::Dim::px(vp_h);
                let root_desc = RawNodeDesc::container()
                    .absolute()
                    .bounds(0.0, 0.0, vp_w, vp_h)
                    .flags(NodeFlags::POINTER_THROUGH)
                    .align(unbound_abi::Align::Center)
                    .justify(unbound_abi::Justify::Center);
                ui.container(DRAG_PROXY_ROOT_KEY ^ 0x1, root_desc, |inner| {
                    inner.add_with_layout(
                        DRAG_PROXY_WIDGET_KEY,
                        hud_desc,
                        unbound_widgets::DragFeedbackHudWidget::new(content.hud_spec, 0)
                            .with_surface_override(unbound_widgets::SurfaceOverride::Style(
                                unbound_widgets::SurfaceStyle::Translucent,
                            )),
                    );
                });
                return;
            }

            // 优先使用代理窗本地已注册的离屏快照外部纹理槽位，严禁跨窗复用源窗字形/外部纹理槽位。
            let preview = if let Some(tex_slot) = content.preview_texture_slot {
                unbound_widgets::DragCompositePreview::Texture {
                    tex_slot,
                    uv_rect: [0.0, 0.0, 1.0, 1.0],
                    corner_radius: content.corner_radius,
                    opacity: content.opacity,
                }
            } else if let Some(snapshot) = content.preview_snapshot {
                unbound_widgets::DragCompositePreview::Snapshot(snapshot)
            } else {
                unbound_widgets::DragCompositePreview::None
            };

            let layout = content.layout.unwrap_or_else(|| {
                let cfg = unbound_widgets::DragCompositeLayoutConfig {
                    cursor_offset: Vec2::new(4.0, 4.0),
                    ..unbound_widgets::DragCompositeLayoutConfig::default()
                };
                unbound_widgets::DragCompositeLayout::solve(
                    Vec2::ZERO,
                    Rect::new(0.0, 0.0, vp_w, vp_h),
                    Vec2::new(
                        content.preview_size.x.max(1.0),
                        content.preview_size.y.max(1.0),
                    ),
                    content.total_count,
                    &content.hud_spec,
                    &cfg,
                    0,
                )
            });

            let mut layout = layout;
            let target_w = layout.window_bounds.size.x.max(1.0).min(vp_w);
            let target_h = layout.window_bounds.size.y.max(1.0).min(vp_h);
            // 当外层视口高度小于复合布局总高时，同步收缩 HUD 区域高度以触发控件层逐级折叠，防止 CJK 底部裁切。
            let win_top = layout.window_bounds.origin.y;
            let max_hud_bottom = win_top + target_h;
            if layout.hud_rect.max().y > max_hud_bottom {
                let avail_h = (max_hud_bottom - layout.hud_rect.origin.y).max(1.0);
                layout.hud_rect.size.y = avail_h.min(layout.hud_rect.size.y);
            }
            let win_left = layout.window_bounds.origin.x;
            let max_hud_right = win_left + target_w;
            if layout.hud_rect.max().x > max_hud_right {
                let avail_w = (max_hud_right - layout.hud_rect.origin.x).max(1.0);
                layout.hud_rect.size.x = avail_w.min(layout.hud_rect.size.x);
            }
            let desc = RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, target_w, target_h)
                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                    layout.preview_z,
                )))
                .flags(NodeFlags::POINTER_THROUGH);
            ui.add_with_layout(
                DRAG_PROXY_WIDGET_KEY,
                desc,
                unbound_widgets::DragCompositeWidget::new(preview, content.hud_spec, layout)
                    .with_surface_override(unbound_widgets::SurfaceOverride::Style(
                        unbound_widgets::SurfaceStyle::Translucent,
                    )),
            );
        });
        view.z_base = z_saved;
    }

    /// 将原生 OLE 向外文件拖出操作的结果回灌给应用运行时。
    pub fn notify_external_file_drag_finished(
        &mut self,
        outcome: unbound_platform::OutboundFileDragOutcome,
    ) -> DirtyFlags {
        self.outbound_drag_active = false;
        let flags = self.dispatch(AppEvent::ExternalFileDragFinished(outcome));
        self.mark(flags);
        flags
    }

    /// 将原生外拖期间 30ms 节流采样得到的外部目标反馈回灌给应用运行时。
    pub fn notify_external_drag_feedback(
        &mut self,
        feedback: unbound_platform::ExternalDragFeedback,
    ) -> DirtyFlags {
        let flags = self.dispatch(AppEvent::ExternalDragFeedback(feedback));
        self.mark(flags);
        flags
    }

    /// 标记或解除指定浮层「真正脱离主窗口由独立 OS 原生子窗独立绘制」的宿主渲染状态。
    ///
    /// 仅当宿主确实为该浮层启用独立原生子窗独立渲染时传 `true`（触发 `Translucent` 降级）；
    /// 切回主窗 GPU 内联绘制或子窗销毁时传 `false`（恢复继承全局材质）。
    pub fn set_native_popup_detached_render(&mut self, id: u64, detached: bool) -> DirtyFlags {
        let changed = if detached {
            self.detached_native_popup_overlays.insert(id)
        } else {
            self.detached_native_popup_overlays.remove(&id)
        };
        if changed {
            self.force_rebuild = true;
            let flags = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            self.mark(flags);
            flags
        } else {
            DirtyFlags::NONE
        }
    }

    /// 查询指定浮层当前是否处于独立 OS 原生子窗独立绘制状态。
    #[must_use]
    pub fn is_native_popup_detached_render(&self, id: u64) -> bool {
        self.detached_native_popup_overlays.contains(&id)
    }

    /// 将平台侧越界原生弹出窗关闭信号回流给应用运行时并同步关闭对应浮层。
    pub fn notify_native_popup_dismissed(&mut self, id: u64) -> DirtyFlags {
        // 必须在 `overlays.close` 移除栈条目之前提取锚点键，用于 250ms 窗口内防重开抑制。
        let suppress_anchors = self
            .overlays
            .stack()
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.node == id)
            .and_then(|entry| {
                let geometry_anchor = entry.geometry_anchor.filter(|&k| k != 0);
                let lifecycle_anchor = entry.lifecycle_anchor.filter(|&k| k != 0);
                (geometry_anchor.is_some() || lifecycle_anchor.is_some())
                    .then_some((geometry_anchor, lifecycle_anchor))
            });
        if let Some((geometry_anchor, lifecycle_anchor)) = suppress_anchors {
            self.native_popup_dismiss_suppress = Some(NativePopupAnchorSuppress {
                geometry_anchor,
                lifecycle_anchor,
                dismissed_at: self.time,
            });
        }
        self.active_native_popups.remove(&id);
        self.detached_native_popup_overlays.remove(&id);
        let _ = self
            .overlays
            .close(id, &mut self.focus, self.collector.focus_tree());
        self.sync_focus_context();
        self.sync_overlay_context();
        let flags = self
            .dispatch(AppEvent::NativePopupDismissed { id })
            .merge(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
        self.mark(flags);
        flags
    }

    /// 响应 OS 强调色变更事件：更新内存快照，若处于跟随状态则刷新主题并派发 [`AppEvent::SystemAccentChanged`]。
    pub fn notify_system_accent_changed(&mut self, color: unbound_math::Color) -> DirtyFlags {
        self.ctx.os_system_accent = Some(color);
        let flags = self
            .dispatch(AppEvent::SystemAccentChanged { color })
            .merge(DirtyFlags::PAINT);
        self.force_rebuild = true;
        self.mark(flags);
        flags
    }

    /// 响应 OS 透明效果开关变更事件：更新内存快照与生效透明闸门，并派发 [`AppEvent::SystemTransparencyChanged`]。
    pub fn notify_system_transparency_changed(&mut self, enabled: bool) -> DirtyFlags {
        self.ctx.os_transparency_enabled = enabled;
        self.ctx.transparency_enabled = enabled;
        let flags = self
            .dispatch(AppEvent::SystemTransparencyChanged { enabled })
            .merge(DirtyFlags::PAINT);
        self.force_rebuild = true;
        self.mark(flags);
        flags
    }

    /// 响应 OS 桌面壁纸变更事件：派发 [`AppEvent::SystemWallpaperChanged`]。
    pub fn notify_system_wallpaper_changed(&mut self) -> DirtyFlags {
        let flags = self
            .dispatch(AppEvent::SystemWallpaperChanged)
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    /// 响应显示器拓扑/分辨率/旋转变更事件：派发 [`AppEvent::DisplayTopologyChanged`]。
    pub fn notify_display_topology_changed(&mut self) -> DirtyFlags {
        let flags = self
            .dispatch(AppEvent::DisplayTopologyChanged)
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    /// 响应虚拟桌面切换或独立壁纸变更事件：派发 [`AppEvent::VirtualDesktopChanged`]。
    pub fn notify_virtual_desktop_changed(&mut self) -> DirtyFlags {
        let flags = self
            .dispatch(AppEvent::VirtualDesktopChanged)
            .merge(DirtyFlags::PAINT);
        self.mark(flags);
        flags
    }

    /// 响应操作系统会话锁定/切换或电源休眠/恢复事件：派发 [`AppEvent::SystemSession`]。
    pub fn notify_system_session_event(&mut self, event: SystemSessionEvent) -> DirtyFlags {
        let flags = self.dispatch(AppEvent::SystemSession(event));
        self.mark(flags);
        flags
    }

    /// 响应 OS 高对比度模式变更事件：在跟随系统主题时同步切换至/退出 `ThemeKind::HighContrast`。
    pub fn notify_high_contrast_changed(&mut self, enabled: bool) -> DirtyFlags {
        if self.ctx.follow_system_theme {
            let next = if enabled {
                ThemeKind::HighContrast
            } else if self.ctx.os_dark_mode {
                ThemeKind::Dark
            } else {
                ThemeKind::Light
            };
            self.set_theme(next);
            DirtyFlags::ALL
        } else {
            DirtyFlags::NONE
        }
    }

    /// Returns whether the current window is pinned above other windows.
    #[must_use]
    pub const fn is_always_on_top(&self) -> bool {
        self.ctx.window_always_on_top
    }

    /// 请求切换当前窗口的系统级真全屏状态。
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.ctx
            .pending_window_commands
            .push(WindowCommand::SetFullscreen(fullscreen));
    }

    /// 返回当前窗口是否处于系统级真全屏状态。
    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.ctx.window_fullscreen
    }

    /// 返回当前窗口是否处于最大化状态。
    #[must_use]
    pub const fn is_maximized(&self) -> bool {
        self.ctx.window_maximized
    }

    /// 返回当前帧主标题栏窗口控制按钮组的逻辑宽度（未注册标题栏或无可见三键时返回 `0.0`）。
    #[must_use]
    pub fn active_caption_buttons_width(&self) -> f32 {
        self.primary_title_bar_binding()
            .map_or(0.0, |b| b.caption_buttons_width)
    }

    /// 应用实例本身，供测试与调试覆盖层检查。
    #[must_use]
    pub fn app(&self) -> &A {
        &self.app
    }

    /// 最近一次求解过程的布局统计信息。
    #[must_use]
    pub fn last_layout_stats(&self) -> LayoutStats {
        self.last_layout_stats
    }

    /// 检查当前活跃浮层是否越出主窗口客户区，并生成 `SyncNativePopup` / `CloseNativePopup` 命令。
    fn sync_native_popups(&mut self) {
        if self.popup_resize_session.suppresses_native_popup_sync() {
            return;
        }
        let vp_w = self.ctx.viewport.x;
        let vp_h = self.ctx.viewport.y;
        let scale = self.ctx.effective_scale();
        let mut desired: FxHashMap<u64, unbound_platform::PopupWindowConfig> = FxHashMap::default();
        for entry in self.overlays.stack().visible_entries() {
            let b = entry.bounds;
            if b.width() <= 0.0 || b.height() <= 0.0 {
                continue;
            }
            let overflows =
                b.origin.x < 0.0 || b.origin.y < 0.0 || b.max().x > vp_w || b.max().y > vp_h;
            if !overflows && !entry.prefer_native_popup {
                continue;
            }
            let screen_rect = unbound_platform::ScreenRect::new(
                self.window_screen_origin.0 + (b.origin.x * scale).round() as i32,
                self.window_screen_origin.1 + (b.origin.y * scale).round() as i32,
                (b.width() * scale).round().max(1.0) as u32,
                (b.height() * scale).round().max(1.0) as u32,
            );
            let anchor_rect = unbound_platform::ScreenRect::new(
                (b.origin.x * scale).round() as i32,
                (b.origin.y * scale).round() as i32,
                (b.width() * scale).round().max(1.0) as u32,
                (b.height() * scale).round().max(1.0) as u32,
            );
            let click_through =
                matches!(entry.kind, unbound_widgets::overlay::OverlayKind::Tooltip);
            let config =
                unbound_platform::PopupWindowConfig::new(self.window_owner_id, screen_rect)
                    .with_anchor_rect(anchor_rect)
                    .with_click_through(click_through);
            desired.insert(entry.node, config);
        }

        for (&id, &config) in &desired {
            if self.active_native_popups.get(&id) != Some(&config) {
                self.active_native_popups.insert(id, config);
                self.window_commands
                    .push(WindowCommand::SyncNativePopup { id, config });
            }
        }
        let stale: Vec<u64> = self
            .active_native_popups
            .keys()
            .copied()
            .filter(|id| !desired.contains_key(id))
            .collect();
        for id in stale {
            self.active_native_popups.remove(&id);
            self.detached_native_popup_overlays.remove(&id);
            self.window_commands
                .push(WindowCommand::CloseNativePopup { id });
        }
    }

    /// 使用 `TextCtx` 预测量待布局控件的固有尺寸，并将测量结果变化同步到重布局脏边界。
    ///
    /// 独立为 `#[inline(never)]` 辅助函数，避免扩大 `layout_pending` 栈帧触发 clippy 栈帧阈值告警。
    #[inline(never)]
    pub(crate) fn measure_pending_widgets(
        &mut self,
        raster_scale: f32,
        dirty_boundaries: &mut Vec<NodeId>,
    ) {
        {
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: &mut self.text_engine,
                cache: &mut self.glyph_cache,
                atlas_clock: self.frame_count,
                raster_scale,
                caret_blink_visible: true,
            };
            for entry in &self.pending {
                let intrinsic = match &entry.spec {
                    WidgetSpec::UiWidget(w) => {
                        let wrap_alert = w
                            .as_any()
                            .downcast_ref::<unbound_widgets::AlertDesc>()
                            .is_some_and(|alert| {
                                alert.rect.height() <= 0.0
                                    && self
                                        .world
                                        .get(entry.node)
                                        .is_some_and(|n| n.desc.has(NodeFlags::WRAP))
                                    && self.world.text(entry.node).is_some()
                            });
                        let wrap_text = w
                            .as_any()
                            .downcast_ref::<crate::dialogs::WrappedTextDesc>()
                            .is_some()
                            && self
                                .world
                                .get(entry.node)
                                .is_some_and(|n| n.desc.has(NodeFlags::WRAP))
                            && self.world.text(entry.node).is_some();
                        if wrap_alert || wrap_text {
                            // 带 `NodeFlags::WRAP` 的折行文本与未定高 Alert 交由布局求解期按父容器可用宽度动态折行测高。
                            None
                        } else {
                            Some(w.intrinsic_size_erased(&mut text_ctx))
                        }
                    }
                    WidgetSpec::Progress { desc, .. } => Some(
                        unbound_widgets::UiWidget::intrinsic_size(desc, &mut text_ctx),
                    ),
                    WidgetSpec::Badge(bg) => {
                        Some(unbound_widgets::UiWidget::intrinsic_size(bg, &mut text_ctx))
                    }
                    WidgetSpec::Divider(div) => Some(unbound_widgets::UiWidget::intrinsic_size(
                        div,
                        &mut text_ctx,
                    )),
                    WidgetSpec::TextInline { text, style, .. } => {
                        let font_scale = self.ctx.font_scale();
                        let scaled_size = (style.font_size * font_scale).max(1.0);
                        if text.is_empty() {
                            Some(Vec2::new(0.0, (scaled_size * 1.35).ceil()))
                        } else {
                            let measured = text_ctx.measure_line(text, scaled_size, style.weight);
                            Some(Vec2::new(
                                measured.x.ceil() + 2.0,
                                measured.y.max(scaled_size * 1.35).ceil(),
                            ))
                        }
                    }
                    WidgetSpec::RichTextLine(desc) => {
                        if desc.word_wrap {
                            // 自动换行富文本交由布局求解期的动态宽度测量回调按父容器可用宽度实时计算高度。
                            None
                        } else {
                            let font_scale = self.ctx.font_scale();
                            let base = scale_text_style(&desc.effective_base_style(), font_scale);
                            let mut spans = desc.effective_spans();
                            if (font_scale - 1.0).abs() > 1e-4 {
                                for span in &mut spans {
                                    span.style = scale_text_style(&span.style, font_scale);
                                }
                            }
                            if desc.text.is_empty() {
                                Some(Vec2::new(0.0, (base.font_size * 1.35).ceil()))
                            } else {
                                let measured =
                                    text_ctx.measure_rich_line(&desc.text, &base, &spans);
                                Some(Vec2::new(
                                    measured.x.ceil() + 2.0,
                                    measured.y.max(base.font_size * 1.35).ceil(),
                                ))
                            }
                        }
                    }
                    WidgetSpec::Image(img) => (img.rect.width() > 0.0 || img.rect.height() > 0.0)
                        .then_some(Vec2::new(img.rect.width(), img.rect.height())),
                    WidgetSpec::ProceduralGrid(grid) => (grid.rect.width() > 0.0
                        || grid.rect.height() > 0.0)
                        .then_some(Vec2::new(grid.rect.width(), grid.rect.height())),
                    WidgetSpec::GradientSurface(grad) => (grad.rect.width() > 0.0
                        || grad.rect.height() > 0.0)
                        .then_some(Vec2::new(grad.rect.width(), grad.rect.height())),
                    WidgetSpec::Checkerboard(cb) => (cb.rect.width() > 0.0
                        || cb.rect.height() > 0.0)
                        .then_some(Vec2::new(cb.rect.width(), cb.rect.height())),
                    WidgetSpec::ExternalImage(desc) => {
                        Some(Vec2::new(desc.size.x.max(0.0), desc.size.y.max(0.0)))
                    }
                    WidgetSpec::Gizmo { desc, .. } => Some(desc.bounds.size),
                    WidgetSpec::VideoSurface(desc) => {
                        Some(Vec2::new(desc.size.x.max(0.0), desc.size.y.max(0.0)))
                    }
                    WidgetSpec::SettingsPreviewCard(desc) => Some(desc.effective_size()),
                    WidgetSpec::CustomViewport(spec) => {
                        let size = spec.size;
                        (size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0)
                            .then_some(size)
                    }
                    WidgetSpec::CanvasDrawList { bounds_hint, .. } => bounds_hint
                        .filter(|s| s.x.is_finite() && s.y.is_finite() && s.x > 0.0 && s.y > 0.0),
                    WidgetSpec::TreeView(spec) => (spec.desc.rect.width() > 0.0
                        && spec.desc.rect.height() > 0.0)
                        .then_some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height())),
                    WidgetSpec::DagTable(spec) => (spec.desc.rect.width() > 0.0
                        && spec.desc.rect.height() > 0.0)
                        .then_some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height())),
                    WidgetSpec::InlineBadgeStrip(spec) => (spec.desc.container_rect.width() > 0.0
                        && spec.desc.container_rect.height() > 0.0)
                        .then_some(Vec2::new(
                            spec.desc.container_rect.width(),
                            spec.desc.container_rect.height(),
                        )),
                    WidgetSpec::ColumnHeaderBar(spec) => {
                        (spec.desc.rect.width() > 0.0).then_some(Vec2::new(
                            spec.desc.rect.width(),
                            if spec.desc.rect.height() > 0.0 {
                                spec.desc.rect.height()
                            } else {
                                unbound_widgets::COLUMN_HEADER_BAR_HEIGHT
                            },
                        ))
                    }
                    WidgetSpec::Minimap { desc, .. } => (desc.rect.width() > 0.0
                        || desc.rect.height() > 0.0)
                        .then_some(Vec2::new(desc.rect.width(), desc.rect.height())),
                    WidgetSpec::TooltipShell { desc, .. } => Some(desc.size),
                    WidgetSpec::ContextMenu(spec) => {
                        Some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height()))
                    }
                    WidgetSpec::CommandPalette(spec) => {
                        Some(Vec2::new(spec.desc.rect.width(), spec.desc.rect.height()))
                    }
                    WidgetSpec::Text { .. }
                    | WidgetSpec::BoxSurface { .. }
                    | WidgetSpec::BoxOutline { .. }
                    | WidgetSpec::InteractiveHit { .. }
                    | WidgetSpec::TitleBarSlotShield
                    | WidgetSpec::ClipScopeBegin { .. }
                    | WidgetSpec::ClipScopeEnd
                    | WidgetSpec::ScrollScopeBegin(_)
                    | WidgetSpec::ScrollScopeEnd
                    | WidgetSpec::VirtualViewportScopeBegin { .. }
                    | WidgetSpec::VirtualViewportScopeEnd
                    | WidgetSpec::FocusScopeBegin(_)
                    | WidgetSpec::FocusScopeEnd
                    | WidgetSpec::RawOutput(_)
                    | WidgetSpec::CustomLayoutWidget { .. }
                    | WidgetSpec::MarqueeOverlay { .. }
                    | WidgetSpec::SurfaceChrome(_)
                    | WidgetSpec::TransformScopeBegin { .. }
                    | WidgetSpec::TransformScopeEnd
                    | WidgetSpec::OpacityScopeBegin { .. }
                    | WidgetSpec::OpacityScopeEnd
                    | WidgetSpec::OpaqueSurfaceScopeBegin
                    | WidgetSpec::OpaqueSurfaceScopeEnd
                    | WidgetSpec::RedactionScopeBegin { .. }
                    | WidgetSpec::RedactionScopeEnd
                    | WidgetSpec::PopupSlideScopeBegin { .. }
                    | WidgetSpec::PopupSlideScopeEnd
                    | WidgetSpec::LayoutTransitionScopeBegin { .. }
                    | WidgetSpec::LayoutTransitionScopeEnd { .. }
                    | WidgetSpec::LayoutTransitionItemBegin { .. }
                    | WidgetSpec::LayoutTransitionItemEnd { .. }
                    | WidgetSpec::LayoutTransitionSuppress(_)
                    | WidgetSpec::OverlayLayoutTransitionBegin { .. }
                    | WidgetSpec::OverlayLayoutTransitionEnd { .. }
                    | WidgetSpec::CanvasTileLayer { .. } => None,
                };
                if let Some(size) = intrinsic {
                    let changed = self.world.get_mut(entry.node).is_some_and(|data| {
                        let prev = data.measure;
                        data.measure = Some(size);
                        prev != Some(size)
                    });
                    if changed {
                        self.world.mark_layout_dirty(entry.node);
                    }
                }
            }
        }
        let measured_boundaries = self.world.dirty_boundaries();
        if !measured_boundaries.is_empty() {
            dirty_boundaries.extend(measured_boundaries);
            dirty_boundaries.sort_by_key(|id| (self.world.get(*id).map_or(0, |n| n.depth), *id));
            dirty_boundaries.dedup();
        }
    }

    /// 在候选节点链中查找当前已进入拖拽态的 `SplitPane` 或 `SplitterBar` 控件键。
    fn find_dragging_split_pane(&self, candidates: &[u64]) -> Option<u64> {
        candidates
            .iter()
            .copied()
            .find(|key| self.is_split_widget_dragging(*key))
    }

    /// 将控件强吸收活跃手势的 `PointerDrag` / `PointerUp` 事件直接路由给原托管控件，
    /// 完成内部状态清理与剪贴板/表单同步，同时跳过 `Application::reduce`。
    fn reduce_absorbed_widget_event(
        &mut self,
        owner_key: u64,
        raw_target: Option<u64>,
        w_evt: unbound_widgets::WidgetInputEvent,
        rebuild_on_change: bool,
    ) -> DirtyFlags {
        let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned() else {
            return DirtyFlags::NONE;
        };
        let sub_key = raw_target.filter(|&k| k != owner_key);
        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
            .with_sub_key(sub_key)
            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
            .with_modifiers(self.current_pointer_modifiers());
        let mut store = self.widget_state.borrow_mut();
        let reduce_outcome = widget.reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store);
        let pending_copy =
            Self::take_widget_pending_clipboard_copy(widget.as_ref(), owner_key, &mut store);
        drop(store);
        if let Some(copy_text) = pending_copy {
            self.ctx.clipboard_set(&copy_text);
        }
        let mut dirty = DirtyFlags::NONE;
        if reduce_outcome.is_consumed() {
            let is_split_pane = self.is_split_widget_key(owner_key);
            if rebuild_on_change || is_split_pane {
                self.force_rebuild = true;
                dirty = dirty.merge(DirtyFlags::ALL);
            } else if self.sync_form_binding(owner_key) {
                dirty = dirty.merge(DirtyFlags::ALL);
            } else {
                dirty = dirty.merge(DirtyFlags::PAINT);
            }
        }
        if dirty != DirtyFlags::NONE {
            self.mark(dirty);
        }
        dirty
    }

    /// 向应用报告挂载 / 卸载差集与焦点变更。
    fn dispatch_lifecycle(&mut self) {
        let occluding = self.window_content_overlay.is_occluding_background();
        let changes = {
            // 钩子运行期间不得持有借用：钩子可能会再次请求同一键的状态。
            // 不透明窗口内容覆盖层激活期间冻结底层工作区既有键，防止滚动位等状态被误回收。
            let mut store = self.widget_state.borrow_mut();
            for (&id, persistence) in &self.managed_scroll_area_persistence {
                if matches!(persistence, unbound_widgets::ScrollPersistence::Persist(_)) {
                    store.retain_key(id);
                }
            }
            store.end_frame_with_occlusion(occluding)
        };
        let mut flags = DirtyFlags::NONE;
        for key in &changes.unmounted {
            flags = flags.merge(
                self.app
                    .lifecycle(&mut self.state, LifecycleEvent::Unmounted(*key)),
            );
        }
        for key in &changes.mounted {
            flags = flags.merge(
                self.app
                    .lifecycle(&mut self.state, LifecycleEvent::Mounted(*key)),
            );
        }

        let focused = self.ctx.focused_raw();
        if focused != self.last_focused {
            if let Some(previous) = self.last_focused {
                flags = flags.merge(
                    self.app
                        .lifecycle(&mut self.state, LifecycleEvent::Blurred(previous)),
                );
            }
            if let Some(current) = focused {
                flags = flags.merge(
                    self.app
                        .lifecycle(&mut self.state, LifecycleEvent::Focused(current)),
                );
            }
            self.last_focused = focused;
        }
        self.mark(flags);
    }

    /// 在指针/键盘路径之外派发单个已解析事件。
    ///
    /// 合成事件的嵌入方（测试、远程控制、脚本桥接）使用此方法，
    /// 而无需深入路由器内部。返回的脏标志已标记在运行时上，因此下一帧 [`Self::frame`] 会重建。
    ///
    pub fn dispatch(&mut self, event: AppEvent) -> DirtyFlags {
        self.dispatch_outcome(event).dirty
    }

    /// 读取最近一次记录的事件冒泡轨迹（仅在检查器开启时采集）。
    #[must_use]
    pub fn last_event_trace(&self) -> Option<&EventTrace> {
        self.inspector.last_event()
    }

    /// 命中键能否解析到世界树中的逻辑节点（即能否展开逻辑父链）。
    ///
    /// 只有 `node_keys` / `UiWorld` 中的节点、或经归属表映射到这类节点的多部件子键
    /// 才算；仅通过 `view.push` / `set_regions` 注入的裸区域必须留给空间栈回退。
    fn resolves_to_world_node(&self, key: u64) -> bool {
        self.node_keys.contains_key(&key)
            || self.world.find_key(key).is_some()
            || self.hit_owners.get(&key).is_some_and(|owner| {
                self.node_keys.contains_key(owner) || self.world.find_key(*owner).is_some()
            })
    }

    /// 判断目标节点键是否为 `TreeView` 展开/折叠箭头子热区（`tree_toggle_node(row_id)`）。
    ///
    /// 展开/折叠箭头语义为单点切换按钮（`Role::Button` / `"Toggle branch"`），
    /// 屏蔽 `AppEvent::DoubleClick` 可彻底杜绝 500ms 内快速连点被 `Click(2)` 与 `DoubleClick` 双翻转抵消。
    fn is_tree_toggle_target(&self, target: u64) -> bool {
        let Some(sem) = self.collector.semantics.get(target) else {
            return false;
        };
        if sem.role != accesskit::Role::Button || sem.label != "Toggle branch" {
            return false;
        }
        let row_id = unbound_widgets::tree_toggle_node(target);
        self.collector
            .semantics
            .get(row_id)
            .is_some_and(|row_sem| row_sem.role == accesskit::Role::TreeItem)
    }

    /// 指针通道冒泡边界（浮层/Portal 根或 `STOP_POINTER_BUBBLE`）。
    fn is_portal_boundary(&self, key: u64, id: NodeId) -> bool {
        self.is_overlay_or_portal_root(key, id)
            || self
                .world
                .get(id)
                .is_some_and(|data| data.desc.has(NodeFlags::STOP_POINTER_BUBBLE))
    }

    /// 沿 `UiWorld` 逻辑父链由内向外收集 `[target, owner?, parent, ...]`，遇到指针冒泡边界即截断。
    ///
    /// 多部件控件的 `sub_hits` 使用 `node ^ (1 << 63)` 一类合成键，本身不在世界树中；
    /// 先借助命中归属表把它接到所属控件节点，否则这类子部件永远收不到冒泡。
    pub(crate) fn ancestors_of(&self, start_key: u64) -> Vec<u64> {
        self.ancestors_with_boundary(start_key, false)
    }

    fn ancestors_with_boundary(&self, start_key: u64, wheel_channel: bool) -> Vec<u64> {
        let mut path = vec![start_key];
        let owner_key = self.hit_owners.get(&start_key).copied();
        let Some(mut curr_id) = self
            .node_keys
            .get(&start_key)
            .copied()
            .or_else(|| owner_key.and_then(|k| self.node_keys.get(&k).copied()))
            .or_else(|| self.world.find_key(start_key))
            .or_else(|| owner_key.and_then(|k| self.world.find_key(k)))
        else {
            return path;
        };
        if let Some(owner) = owner_key.filter(|k| *k != start_key && !path.contains(k)) {
            path.push(owner);
        }
        let is_boundary = |k: u64, id: NodeId| {
            if wheel_channel {
                self.is_wheel_boundary(k, id)
            } else {
                self.is_portal_boundary(k, id)
            }
        };
        if is_boundary(start_key, curr_id)
            || owner_key.is_some_and(|owner| is_boundary(owner, curr_id))
        {
            return path;
        }
        let mut seen = FxHashSet::default();
        seen.insert(start_key);
        if let Some(owner) = owner_key {
            seen.insert(owner);
        }
        for _ in 0..MAX_BUBBLE_DEPTH {
            let Some(data) = self.world.get(curr_id) else {
                break;
            };
            let parent_id = data.parent;
            if parent_id == curr_id {
                break;
            }
            let Some(parent_data) = self.world.get(parent_id) else {
                break;
            };
            let parent_key = parent_data.desc.key;
            if parent_key != 0 && seen.insert(parent_key) {
                path.push(parent_key);
                if is_boundary(parent_key, parent_id) {
                    break;
                }
            }
            curr_id = parent_id;
        }
        path
    }

    /// 沿逻辑父链派发离散事件，直到所有祖先处理完毕或某一级返回 [`Propagation::Stop`]。
    fn dispatch_bubbling(
        &mut self,
        kind: &'static str,
        target: u64,
        make_event: impl FnMut(u64) -> AppEvent,
    ) -> DirtyFlags {
        self.dispatch_bubbling_inner(kind, target, make_event).0
    }

    /// 沿逻辑父链派发离散事件，同时返回触发 [`Propagation::Stop`] 的消费节点键。
    pub(crate) fn dispatch_bubbling_inner(
        &mut self,
        kind: &'static str,
        target: u64,
        make_event: impl FnMut(u64) -> AppEvent,
    ) -> (DirtyFlags, Option<u64>) {
        let path = self.ancestors_of(target);
        self.dispatch_bubbling_with_path(kind, target, path, make_event)
    }

    /// 按显式冒泡路径派发离散事件，返回 `(脏标志, 触发 Stop 的节点键)`。
    fn dispatch_bubbling_with_path(
        &mut self,
        kind: &'static str,
        target: u64,
        path: Vec<u64>,
        mut make_event: impl FnMut(u64) -> AppEvent,
    ) -> (DirtyFlags, Option<u64>) {
        let mut trace = BubbleTrace::new(kind, self.inspector.enabled());
        let mut flags = DirtyFlags::NONE;
        let mut stopped_at: Option<u64> = None;
        let mut hit_title_bar: Option<u64> = None;
        let mut hit_slot_shield = false;
        for node in path {
            trace.visit(node);
            if self.title_bar_bindings.contains_key(&node) {
                hit_title_bar = Some(node);
            }
            if self.title_bar_slot_shields.contains(&node) {
                hit_slot_shield = true;
            }
            self.ctx.event_target = Some(node);
            let outcome = self.dispatch_outcome(make_event(node));
            flags = flags.merge(outcome.dirty);
            if outcome.propagation == Propagation::Stop {
                trace.stop(node);
                stopped_at = Some(node);
                self.last_pointer_down_stopped = true;
                break;
            }
        }
        self.ctx.event_target = None;
        if stopped_at.is_none() && !hit_slot_shield {
            if let Some(tb_root) = hit_title_bar {
                if let Some(binding) = self.title_bar_bindings.get(&tb_root).copied() {
                    match make_event(tb_root) {
                        AppEvent::PointerDown {
                            button: PointerButton::Left,
                            click_count,
                            ..
                        } => {
                            if click_count >= 2 {
                                self.window_commands.push(WindowCommand::ToggleMaximize);
                            } else if !binding.software_drag {
                                self.window_commands.push(WindowCommand::StartDrag);
                            }
                        }
                        AppEvent::ContextMenu { pos, .. }
                            if target == tb_root || target == mix_key(tb_root, 1) =>
                        {
                            self.window_commands.push(WindowCommand::ShowSystemMenu {
                                pos: Some((pos.x, pos.y)),
                            });
                        }
                        AppEvent::Click { .. } => {
                            if target == binding.minimize_id {
                                self.window_commands.push(WindowCommand::Minimize);
                            } else if target == binding.maximize_id {
                                self.window_commands.push(WindowCommand::ToggleMaximize);
                            } else if target == binding.close_id {
                                self.window_commands.push(WindowCommand::RequestClose);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        trace.finish(&mut self.inspector);
        (flags, stopped_at)
    }

    pub(crate) fn sync_form_binding(&mut self, key: u64) -> bool {
        let has_form = self.form_bindings.contains(key);
        let has_slider_action = self.form_bindings.contains_slider_action(key);
        if !has_form && !has_slider_action {
            return false;
        }
        let mut applied = false;
        if has_slider_action {
            let mut store = self.widget_state.borrow_mut();
            if let Some(&val) = store.get::<f32>(key) {
                applied |= self.form_bindings.apply_slider_action(key, val, &mut store);
            }
        }
        if !has_form {
            return applied;
        }
        let maybe_val = {
            let store = self.widget_state.borrow();
            if let Some(st) = store.get::<unbound_widgets::TextEditState>(key) {
                Some(WidgetValue::Text(st.text().to_owned()))
            } else if let Some(st) = store.get::<unbound_widgets::SearchBoxState>(key) {
                Some(WidgetValue::Text(st.query().to_owned()))
            } else if let Some(&val) = store.get::<f32>(key) {
                Some(WidgetValue::Float(val))
            } else if let Some(&b) = store.get::<bool>(key) {
                Some(WidgetValue::Bool(b))
            } else if let Some(&cs) = store.get::<unbound_widgets::CheckState>(key) {
                Some(WidgetValue::Bool(
                    cs == unbound_widgets::CheckState::Checked,
                ))
            } else if let Some(tb) = store.get::<unbound_widgets::ToggleButtonState>(key) {
                Some(WidgetValue::Bool(tb.checked))
            } else if let Some(st) = store.get::<unbound_widgets::SelectState>(key) {
                st.selected.map(WidgetValue::Index)
            } else {
                None
            }
        };
        if let Some(val) = maybe_val {
            applied
                || self
                    .form_bindings
                    .apply(key, &mut *self.state as &mut dyn Any, &val)
        } else {
            applied
        }
    }

    /// 首趟布局完成后，按容器实测宽度对所有已声明 `PathPicker` 执行滞回收敛判定（ADR-0071）。
    ///
    /// 返回 `true` 表示至少有一个 `PathPicker` 发生宽/窄形态切换，需要同帧 `convergence_pass == 1` 重排。
    fn reconcile_panel_stack_viewports(&mut self) -> bool {
        let active_keys: Vec<u64> = self.active_panel_stacks.borrow().clone();
        if active_keys.is_empty() {
            return false;
        }
        let store = self.widget_state.borrow();
        for stack_key in active_keys {
            let Some(ps) = store.get::<PanelStackRuntimeState>(stack_key) else {
                continue;
            };
            let Some(&node_id) = self.node_keys.get(&ps.scroll_key) else {
                continue;
            };
            let Some(data) = self.world.get(node_id) else {
                continue;
            };
            let actual_h = data.world_rect.height();
            let actual_w = data.world_rect.width();
            if actual_h.is_finite()
                && actual_h > 0.0
                && (actual_h - ps.last_layout_viewport_height).abs() > 0.5
            {
                return true;
            }
            if actual_w.is_finite()
                && actual_w > 0.0
                && (actual_w - ps.last_layout_stack_width).abs() > 0.5
            {
                return true;
            }
        }
        false
    }

    fn reconcile_adaptive_path_pickers(&mut self) -> bool {
        if self.registered_path_pickers.is_empty() {
            return false;
        }
        let mut needs_repass = false;
        let mut store = self.widget_state.borrow_mut();
        for &root_key in &self.registered_path_pickers {
            let Some(&node_id) = self.node_keys.get(&root_key) else {
                continue;
            };
            let Some(data) = self.world.get(node_id) else {
                continue;
            };
            let width = data.world_rect.width();
            if !width.is_finite() || width <= 0.0 {
                continue;
            }
            let st = store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
            let prev_compact = st.compact;
            let next_compact = unbound_widgets::resolve_path_picker_compact(width, prev_compact);
            st.layout_initialized = true;
            if next_compact != prev_compact {
                st.compact = next_compact;
                needs_repass = true;
            }
        }
        needs_repass
    }

    /// 每帧布局求解完成后收集所有可见、非禁用、非只读且启用拖放的 `PathPicker` 命中表，
    /// 并基于 `widget_clipped_rect` 剔除滚出或被裁剪出视口的矩形，同步刷新只读快照句柄。
    fn collect_path_picker_drop_targets(&mut self) {
        let top_modal = self.overlays.top_modal_node();
        let mut collected = Vec::with_capacity(self.registered_path_pickers_meta.len());

        for meta in &self.registered_path_pickers_meta {
            if !meta.accepts_external_drop {
                continue;
            }
            let Some(rect) = self.runtime_widget_clipped_rect(meta.root_key) else {
                continue;
            };
            let overlay_layer = self
                .overlays
                .stack()
                .entries()
                .iter()
                .rev()
                .find(|entry| self.is_node_descendant_of_overlay(meta.root_key, entry.node))
                .map_or(PathPickerOverlayLayer::Flow, |entry| {
                    if entry.kind == unbound_widgets::overlay::OverlayKind::Modal {
                        PathPickerOverlayLayer::Modal {
                            overlay_key: entry.node,
                        }
                    } else {
                        PathPickerOverlayLayer::Overlay {
                            overlay_key: entry.node,
                            kind: entry.kind,
                        }
                    }
                });
            let blocked_by_modal = top_modal.is_some_and(|modal_key| {
                !self.is_node_descendant_of_overlay(meta.root_key, modal_key)
            });
            collected.push(PathPickerDropTargetInfo {
                root_key: meta.root_key,
                input_key: meta.input_key,
                rect,
                z: meta.z,
                mode: meta.mode,
                accept_extensions: meta.accept_extensions.clone(),
                overlay_layer,
                blocked_by_modal,
                labels: meta.labels.clone(),
            });
        }

        self.path_picker_drop_targets = collected.clone();
        self.path_picker_drop_targets_handle.update(collected);
    }

    /// 执行单行输入框或 `PathPicker` 的提交规范化与 `on_commit` 回调派发。
    ///
    /// - `force == true`（如按下 `Enter`）：无论与上次提交是否相同均触发 `on_commit`；
    /// - `force == false`（如失焦 Blur）：仅当规范化后的文本相对上次提交有变更时触发 `on_commit`。
    fn commit_text_input(&mut self, input_key: u64, force: bool) -> bool {
        let current = {
            let store = self.widget_state.borrow();
            store
                .get::<unbound_widgets::TextEditState>(input_key)
                .map(|st| st.text().to_owned())
        };
        let Some(current) = current else {
            return false;
        };

        if let Some(&root_key) = self.path_picker_inputs.get(&input_key) {
            let normalized = unbound_widgets::normalize_path_input(&current);
            let mut mutated = false;
            if normalized != current {
                if let Some(st) = self
                    .widget_state
                    .borrow_mut()
                    .get_mut::<unbound_widgets::TextEditState>(input_key)
                {
                    st.set_text(&normalized);
                }
                let _ = self.sync_form_binding(input_key);
                mutated = true;
            }
            let should_commit = {
                let mut store = self.widget_state.borrow_mut();
                let runtime_state =
                    store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
                let changed = runtime_state.last_committed.as_deref() != Some(normalized.as_str());
                if force || changed {
                    runtime_state.last_committed = Some(normalized.clone());
                    true
                } else {
                    false
                }
            };
            if should_commit {
                let val = WidgetValue::Text(normalized);
                if self.form_bindings.apply_commit(
                    input_key,
                    &mut *self.state as &mut dyn Any,
                    &val,
                ) {
                    mutated = true;
                }
            }
            return mutated;
        }

        if !self.form_bindings.contains_commit(input_key) {
            return false;
        }
        let changed = self
            .text_input_last_committed
            .get(&input_key)
            .is_none_or(|prev| prev != &current);
        if !force && !changed {
            return false;
        }
        self.text_input_last_committed
            .insert(input_key, current.clone());
        self.form_bindings.apply_commit(
            input_key,
            &mut *self.state as &mut dyn Any,
            &WidgetValue::Text(current),
        )
    }

    /// 触发指定托管 `PathPicker` 浏览按钮的异步文件/目录对话框（内置防重入与零 I/O 初始目录解析）。
    fn trigger_managed_path_picker_browse(&mut self, browse_key: u64) -> bool {
        let Some(binding) = self.managed_path_pickers.get(&browse_key).cloned() else {
            return false;
        };
        if binding.disabled {
            return false;
        }
        if self.in_flight_path_pickers.contains_key(&binding.root_key) {
            return true;
        }
        self.in_flight_path_pickers
            .insert(binding.root_key, binding.options.append_subdir.clone());

        let current_text = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(binding.input_key)
            .map(|st| st.text().to_owned())
            .unwrap_or_default();
        let mut config = binding.options.config.clone();
        config.initial_dir = crate::path_picker_dialog::resolve_dialog_initial_dir(
            binding.mode,
            &current_text,
            config.initial_dir.as_deref(),
        );

        let Some(sender) = self.ctx.event_sender() else {
            self.in_flight_path_pickers.remove(&binding.root_key);
            return false;
        };
        let root_key = binding.root_key;
        let finish = move |path: Option<std::path::PathBuf>| {
            let _ = sender.send(AppEvent::PathPickerDialogCompleted {
                key: root_key,
                path,
            });
        };

        match binding.mode {
            unbound_widgets::PathPickerMode::Directory => {
                unbound_platform::pick_folder_async(config, finish);
            }
            unbound_widgets::PathPickerMode::File => {
                unbound_platform::open_file_async(config, finish);
            }
            unbound_widgets::PathPickerMode::SaveFile => {
                unbound_platform::save_file_async(config, finish);
            }
        }
        true
    }

    /// 懒初始化后台异步路径补全器并提交一次目录枚举请求（结果经 `async_sender` + `SharedAppWaker` 回推为 [`AppEvent::PathCompletionReady`]）。
    pub fn request_path_completion(
        &mut self,
        root_key: u64,
        query: impl Into<String>,
        mode: unbound_widgets::PathPickerMode,
        accept_extensions: Vec<String>,
    ) -> Option<u64> {
        let sender = self.ctx.event_sender()?;
        let completer = self.path_completer.get_or_insert_with(|| {
            crate::path_completion::AsyncPathCompleter::with_callback(move |res| {
                let _ = sender.send(AppEvent::PathCompletionReady {
                    key: res.key,
                    query_seq: res.query_seq,
                    query: res.query,
                    suggestions: res.suggestions,
                });
            })
        });
        let seq = completer.request(root_key, query, mode, accept_extensions);
        Some(seq)
    }

    /// 读取指定根键最近一次已接受（通过 `query_seq` 防乱序校验）的异步补全候选列表。
    #[must_use]
    pub fn path_completion_suggestions(&self, root_key: u64) -> &[String] {
        self.path_completion_cache
            .get(&root_key)
            .map_or(&[], |(_, _, suggestions)| suggestions.as_slice())
    }

    /// 将当前 `PathPickerCompletionState` 内存历史同步至显式声明的 `history_persist_key` 持久化缓存（零磁盘 I/O，ADR-0062）。
    fn persist_path_picker_history(&mut self, root_key: u64, dropdown_key: u64) {
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(root_key);
        let Some(persist_key) = self
            .managed_path_pickers
            .get(&browse_key)
            .and_then(|b| b.history_persist_key.clone())
        else {
            return;
        };
        let entries: Vec<String> = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
            .map(|comp| {
                comp.search
                    .history
                    .iter()
                    .map(|e| e.query.clone())
                    .collect()
            })
            .unwrap_or_default();
        if entries.is_empty() {
            self.path_picker_persisted_history.remove(&persist_key);
        } else {
            self.path_picker_persisted_history
                .insert(persist_key, entries);
        }
    }

    /// 排空并应用 `PathPickerCompletionState` 产生的补全/历史交互事件。
    ///
    /// 返回是否消费并需要刷新 UI。
    fn drain_path_picker_completion_events(&mut self, root_key: u64, input_key: u64) -> bool {
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let events = {
            let mut store = self.widget_state.borrow_mut();
            let Some(comp) =
                store.get_mut::<unbound_widgets::PathPickerCompletionState>(dropdown_key)
            else {
                return false;
            };
            comp.drain_events()
        };
        if events.is_empty() {
            return false;
        }
        let browse_key = unbound_widgets::PathPickerDesc::browse_key(root_key);
        let layer_key = unbound_widgets::PathPickerDesc::dropdown_overlay_key(root_key);
        let mut changed = false;
        for evt in events {
            match evt {
                unbound_widgets::PathPickerCompletionEvent::RequestCompletion(query) => {
                    if let Some(binding) = self.managed_path_pickers.get(&browse_key).cloned()
                        && binding.fs_completion
                        && !binding.disabled
                    {
                        let _ = self.request_path_completion(
                            root_key,
                            query,
                            binding.mode,
                            binding.accept_extensions,
                        );
                    }
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::TextUpdated(text) => {
                    self.ctx.set_text_input_value(input_key, text);
                    let _ = self.sync_form_binding(input_key);
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::Committed(raw_path) => {
                    let final_path = unbound_widgets::normalize_path_input(&raw_path);
                    self.ctx.set_text_input_value(input_key, final_path.clone());
                    {
                        let mut store = self.widget_state.borrow_mut();
                        let runtime_state = store
                            .entry::<crate::path_picker_dialog::PathPickerRuntimeState>(root_key);
                        runtime_state.last_committed = Some(final_path.clone());
                    }
                    self.persist_path_picker_history(root_key, dropdown_key);
                    let _ = self.sync_form_binding(input_key);
                    let _ = self.form_bindings.apply_commit(
                        input_key,
                        &mut *self.state as &mut dyn Any,
                        &WidgetValue::Text(final_path),
                    );
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::HistoryDeleted(_)
                | unbound_widgets::PathPickerCompletionEvent::HistoryCleared(_)
                | unbound_widgets::PathPickerCompletionEvent::HistoryRestored(_) => {
                    self.persist_path_picker_history(root_key, dropdown_key);
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::FocusBrowseButton => {
                    let _ = self.overlays.close(
                        layer_key,
                        &mut self.focus,
                        self.collector.focus_tree(),
                    );
                    self.sync_overlay_context();
                    self.ctx.request_focus = Some((browse_key, FocusCause::Keyboard));
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::DropdownToggled(open) => {
                    if !open {
                        let _ = self.overlays.close(
                            layer_key,
                            &mut self.focus,
                            self.collector.focus_tree(),
                        );
                        self.sync_overlay_context();
                    }
                    self.force_rebuild = true;
                    changed = true;
                }
                unbound_widgets::PathPickerCompletionEvent::EscapePassthrough => {}
            }
        }
        changed
    }

    /// `PathPicker` 输入文本变更时驱动 `PathPickerCompletionState::on_text_changed` 与异步路径补全。
    fn on_path_picker_text_changed(&mut self, input_key: u64) {
        let Some(&root_key) = self.path_picker_inputs.get(&input_key) else {
            return;
        };
        let Some(desc) = self.path_picker_descs.get(&root_key).cloned() else {
            return;
        };
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let new_text = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::TextEditState>(input_key)
            .map_or_else(String::new, |st| st.text().to_owned());
        {
            let mut store = self.widget_state.borrow_mut();
            let comp = store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
            comp.on_text_changed(&desc, &new_text);
        }
        let _ = self.drain_path_picker_completion_events(root_key, input_key);
        self.force_rebuild = true;
    }

    /// 尝试由 `PathPickerCompletionState` 消费补全/历史键盘事件（返回 `true` 表示已消费）。
    pub(crate) fn try_handle_path_picker_completion_key(
        &mut self,
        input_key: u64,
        key: AppKey,
        modifiers: Modifiers,
    ) -> bool {
        let Some(&root_key) = self.path_picker_inputs.get(&input_key) else {
            return false;
        };
        let Some(key_name) = key.chord_name() else {
            return false;
        };
        if !matches!(
            key_name,
            "Escape" | "ArrowDown" | "ArrowUp" | "Tab" | "ArrowRight" | "Delete" | "Enter"
        ) {
            return false;
        }
        let Some(desc) = self.path_picker_descs.get(&root_key).cloned() else {
            return false;
        };
        if desc.disabled {
            return false;
        }
        let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(root_key);
        let consumed = {
            let mut store = self.widget_state.borrow_mut();
            let (current_text, cursor_at_end) = store
                .get::<unbound_widgets::TextEditState>(input_key)
                .map_or_else(
                    || (desc.value.clone(), true),
                    |st| (st.text().to_owned(), st.cursor() >= st.text().len()),
                );
            let comp = store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
            comp.search.edit.set_text(&current_text);
            comp.handle_key(
                &desc,
                key_name,
                modifiers.shift,
                modifiers.ctrl,
                modifiers.alt,
                modifiers.meta,
                cursor_at_end,
            )
        };
        let _ = self.drain_path_picker_completion_events(root_key, input_key);
        if consumed {
            self.force_rebuild = true;
        }
        consumed
    }

    /// 将命中键反解为所属标签栏键与子热区类型（标签主体、关闭按钮或新建按钮）。
    fn resolve_tab_sub_hit(&self, node: u64) -> Option<(u64, TabSubHit)> {
        let owner = *self.hit_owners.get(&node)?;
        let (_, widget) = self.mounted_widgets.get(&owner)?;
        let tabs_desc = widget
            .as_any()
            .downcast_ref::<unbound_widgets::TabsDesc>()?;
        if node == unbound_widgets::tab_add_node(owner) {
            return Some((owner, TabSubHit::Add));
        }
        if node == unbound_widgets::tab_add_dropdown_node(owner) {
            return Some((owner, TabSubHit::AddDropdown));
        }
        if node == unbound_widgets::tab_list_dropdown_node(owner) {
            return Some((owner, TabSubHit::TabListDropdown));
        }
        if node == unbound_widgets::tab_scroll_left_node(owner) {
            return Some((owner, TabSubHit::ScrollLeft));
        }
        if node == unbound_widgets::tab_scroll_right_node(owner) {
            return Some((owner, TabSubHit::ScrollRight));
        }
        for action in &tabs_desc.leading_actions {
            if let unbound_widgets::TabStripAction::IconButton { id, disabled, .. } = action
                && !*disabled
                && node == unbound_widgets::tab_leading_action_node(owner, *id)
            {
                return Some((owner, TabSubHit::Action(*id)));
            }
        }
        for action in &tabs_desc.trailing_actions {
            if let unbound_widgets::TabStripAction::IconButton { id, disabled, .. } = action
                && !*disabled
                && node == unbound_widgets::tab_trailing_action_node(owner, *id)
            {
                return Some((owner, TabSubHit::Action(*id)));
            }
        }
        for (idx, item) in tabs_desc.items.iter().enumerate() {
            if node == unbound_widgets::tab_close_node(owner, idx) {
                return Some((
                    owner,
                    TabSubHit::Close(TabHitTarget {
                        index: idx,
                        id: item.id,
                    }),
                ));
            }
            if node == unbound_widgets::tab_item_node(owner, idx) {
                return Some((
                    owner,
                    TabSubHit::Item {
                        target: TabHitTarget {
                            index: idx,
                            id: item.id,
                        },
                        closable: tabs_desc.closable && item.closable && !item.pinned,
                    },
                ));
            }
        }
        None
    }

    /// 反解右键上下文菜单命中的标签目标。
    fn resolve_tab_context_target(&self, node: u64) -> Option<(u64, TabHitTarget)> {
        match self.resolve_tab_sub_hit(node)? {
            (tabs_key, TabSubHit::Item { target, .. }) | (tabs_key, TabSubHit::Close(target)) => {
                Some((tabs_key, target))
            }
            _ => None,
        }
    }

    /// 对指定会话内的懒加载子菜单项执行去重派发 [`AppEvent::ContextMenuSubmenuOpening`]。
    fn dispatch_lazy_submenu_opening(
        &mut self,
        owner_key: u64,
        session: unbound_widgets::SessionToken,
        item_id: unbound_widgets::MenuItemId,
    ) -> DirtyFlags {
        let entry = self
            .context_menu_lazy_dispatched
            .entry(owner_key)
            .or_insert_with(|| (session, FxHashSet::default()));
        if entry.0 != session {
            entry.0 = session;
            entry.1.clear();
        }
        if !entry.1.insert(item_id.clone()) {
            return DirtyFlags::NONE;
        }
        self.dispatch(AppEvent::ContextMenuSubmenuOpening { session, item_id })
    }

    /// 统一拦截已挂载只读输入、通用可选文本与 5 类提示组件的挂起剪贴板复制请求。
    fn take_widget_pending_clipboard_copy(
        widget: &dyn ErasedUiWidget,
        owner_key: u64,
        store: &mut WidgetStateStore,
    ) -> Option<String> {
        let any = widget.as_any();
        if any.is::<unbound_widgets::ReadOnlyInputDesc>() {
            store
                .get_mut::<unbound_widgets::ReadOnlyInputState>(owner_key)
                .and_then(unbound_widgets::ReadOnlyInputState::take_pending_clipboard_copy)
        } else if any.is::<unbound_widgets::SelectableTextDesc>() {
            store
                .get_mut::<unbound_widgets::SelectableTextState>(owner_key)
                .and_then(unbound_widgets::SelectableTextState::take_pending_clipboard_copy)
        } else if any.is::<unbound_widgets::AlertDesc>()
            || any.is::<unbound_widgets::ToastEntry>()
            || any.is::<unbound_widgets::BannerDesc>()
        {
            store
                .get_mut::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(unbound_widgets::NoticeCopyState::take_pending_clipboard_copy)
        } else if any.is::<unbound_widgets::notice::NoticeEntry>()
            || any.is::<crate::notice_host::ManagedNoticeCardWidget>()
        {
            store
                .get_mut::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                .and_then(|st| st.copy_state.take_pending_clipboard_copy())
        } else {
            None
        }
    }

    /// 返回已挂载只读可选文本或提示家族控件的完整文本及是否存在非空选区。
    pub(crate) fn selectable_widget_info(&self, owner_key: u64) -> Option<(String, bool)> {
        let (_, widget) = self.mounted_widgets.get(&owner_key)?;
        let any = widget.as_any();
        let store = self.widget_state.borrow();
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>() {
            let has_sel = store
                .get::<unbound_widgets::SelectableTextState>(owner_key)
                .is_some_and(unbound_widgets::SelectableTextState::has_selection);
            Some((desc.text.clone(), has_sel))
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            let has_sel = store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .is_some_and(unbound_widgets::NoticeCopyState::has_selection);
            Some((desc.copy_text(), has_sel))
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            let has_sel = store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .is_some_and(unbound_widgets::NoticeCopyState::has_selection);
            Some((desc.copy_text(), has_sel))
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            let has_sel = store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .is_some_and(unbound_widgets::NoticeCopyState::has_selection);
            Some((desc.copy_text(), has_sel))
        } else if let Some(entry) = any
            .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
            .or_else(|| {
                any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                    .map(crate::notice_host::ManagedNoticeCardWidget::entry)
            })
        {
            if !entry.copyable {
                return None;
            }
            let has_sel = store
                .get::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                .is_some_and(|st| st.copy_state.has_selection());
            Some((unbound_widgets::notice::notice_copy_text(entry), has_sel))
        } else {
            None
        }
    }

    /// 执行内置右键菜单「Copy」：优先复制非空选区，无选区时回退复制整段提示/文本。
    fn selectable_widget_copy(&mut self, owner_key: u64) -> Option<String> {
        let (_, widget) = self.mounted_widgets.get(&owner_key).cloned()?;
        let any = widget.as_any();
        let store = self.widget_state.borrow();
        let payload = if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>()
        {
            store
                .get::<unbound_widgets::SelectableTextState>(owner_key)
                .and_then(|st| st.selection().selected_text(&desc.text))
                .map(str::to_owned)
                .unwrap_or_else(|| desc.text.clone())
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(owner_key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        } else {
            let entry = any
                .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
                .or_else(|| {
                    any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                        .map(crate::notice_host::ManagedNoticeCardWidget::entry)
                })?;
            if !entry.copyable {
                return None;
            }
            let full = unbound_widgets::notice::notice_copy_text(entry);
            store
                .get::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                .and_then(|st| st.copy_state.selected_text(&full))
                .map(str::to_owned)
                .unwrap_or(full)
        };
        drop(store);
        if payload.is_empty() {
            return None;
        }
        self.ctx.clipboard_set(&payload);
        Some(payload)
    }

    /// 执行内置右键菜单「Select All」并同步焦点到目标控件。
    fn selectable_widget_select_all(&mut self, owner_key: u64) -> bool {
        let Some((_, widget)) = self.mounted_widgets.get(&owner_key).cloned() else {
            return false;
        };
        let any = widget.as_any();
        let mut store = self.widget_state.borrow_mut();
        let changed = if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>()
        {
            let st = store.entry::<unbound_widgets::SelectableTextState>(owner_key);
            st.sync_text(&desc.text);
            st.select_all()
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            store
                .entry::<unbound_widgets::NoticeCopyState>(owner_key)
                .select_all(&desc.copy_text())
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            store
                .entry::<unbound_widgets::NoticeCopyState>(owner_key)
                .select_all(&desc.copy_text())
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            store
                .entry::<unbound_widgets::NoticeCopyState>(owner_key)
                .select_all(&desc.copy_text())
        } else if let Some(entry) = any
            .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
            .or_else(|| {
                any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                    .map(crate::notice_host::ManagedNoticeCardWidget::entry)
            })
        {
            if !entry.copyable {
                false
            } else {
                store
                    .entry::<unbound_widgets::notice::NoticeWidgetState>(owner_key)
                    .copy_state
                    .select_all(&unbound_widgets::notice::notice_copy_text(entry))
            }
        } else {
            false
        };
        drop(store);
        let focus_fid = FocusId::new(owner_key);
        let tree = self.collector.focus_tree();
        if tree.is_focusable(focus_fid) {
            let changed = self
                .focus
                .request_focus_in_tree(tree, focus_fid, FocusCause::Pointer);
            self.sync_focus_context();
            if let Some(fc) = changed {
                let _ = self.emit_focus_changed(fc);
            }
        }
        changed
    }

    /// 查询指定已挂载控件当前是否存在非空文本选区（便于 Toast 堆栈同步暂停自动过期）。
    #[must_use]
    pub fn widget_has_active_text_selection(&self, key: u64) -> bool {
        self.selectable_widget_info(key)
            .is_some_and(|(_, has_sel)| has_sel)
    }

    /// 查询指定已挂载控件当前选中的文本子串。
    #[must_use]
    pub fn widget_selected_text(&self, key: u64) -> Option<String> {
        let (_, widget) = self.mounted_widgets.get(&key)?;
        let any = widget.as_any();
        let store = self.widget_state.borrow();
        if let Some(desc) = any.downcast_ref::<unbound_widgets::SelectableTextDesc>() {
            store
                .get::<unbound_widgets::SelectableTextState>(key)
                .and_then(|st| st.selection().selected_text(&desc.text))
                .map(str::to_owned)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::AlertDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::ToastEntry>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
        } else if let Some(desc) = any.downcast_ref::<unbound_widgets::BannerDesc>() {
            let full = desc.copy_text();
            store
                .get::<unbound_widgets::NoticeCopyState>(key)
                .and_then(|st| st.selected_text(&full))
                .map(str::to_owned)
        } else if let Some(entry) = any
            .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
            .or_else(|| {
                any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                    .map(crate::notice_host::ManagedNoticeCardWidget::entry)
            })
        {
            if !entry.copyable {
                return None;
            }
            let full = unbound_widgets::notice::notice_copy_text(entry);
            store
                .get::<unbound_widgets::notice::NoticeWidgetState>(key)
                .and_then(|st| st.copy_state.selected_text(&full))
                .map(str::to_owned)
        } else {
            None
        }
    }

    /// 检查给定已挂载控件是否属于密码字段、显式 `copyable == false` 或已完全裁剪不可见节点。
    fn is_widget_copy_blocked(&self, key: u64) -> bool {
        if let Some((_, widget)) = self.mounted_widgets.get(&key) {
            let any = widget.as_any();
            if any
                .downcast_ref::<unbound_widgets::TextInputDesc>()
                .is_some_and(|desc| desc.password)
            {
                return true;
            }
            if any
                .downcast_ref::<unbound_widgets::notice::NoticeEntry>()
                .or_else(|| {
                    any.downcast_ref::<crate::notice_host::ManagedNoticeCardWidget>()
                        .map(crate::notice_host::ManagedNoticeCardWidget::entry)
                })
                .is_some_and(|entry| !entry.copyable)
            {
                return true;
            }
        }
        if let Some(rect) = self.widget_rect(key) {
            if rect.size.x <= 0.0 || rect.size.y <= 0.0 {
                return true;
            }
        }
        if let Some(node) = self.semantics().get(key) {
            if text_copy_fallback::is_sensitive_a11y_node(node) {
                return true;
            }
        }
        false
    }

    /// 返回最近一帧 `UiCanvas` 上报的连续文本 Arena 只读视图。
    #[must_use]
    pub fn last_frame_text_arena(&self) -> &text_copy_fallback::FrameTextArena {
        &self.last_frame_text_arena
    }

    /// 按稳定语义 [`unbound_widgets::MenuItemId`] 执行内置文本右键菜单动作。
    fn activate_builtin_text_menu_item(&mut self, menu: &BuiltinTextContextMenu, item_id: &str) {
        match item_id {
            BUILTIN_CUT_TEXT_MENU_ID
                if menu.mode == text_copy_fallback::BuiltinTextContextMenuMode::Editable =>
            {
                let _ = self.try_dispatch_command_to_mounted_widget(
                    menu.target_key,
                    &CommandId::new(unbound_input::builtin_commands::TEXT_CUT),
                    unbound_input::TriggerPhase::Press,
                );
            }
            BUILTIN_COPY_TEXT_MENU_ID => match menu.mode {
                text_copy_fallback::BuiltinTextContextMenuMode::Editable => {
                    let _ = self.try_dispatch_command_to_mounted_widget(
                        menu.target_key,
                        &CommandId::new(unbound_input::builtin_commands::TEXT_COPY),
                        unbound_input::TriggerPhase::Press,
                    );
                }
                text_copy_fallback::BuiltinTextContextMenuMode::Selectable => {
                    let _ = self.selectable_widget_copy(menu.target_key);
                }
                text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly => {
                    if let Some(payload) = menu.copy_payload.as_deref() {
                        self.ctx.clipboard_set(payload);
                    }
                }
                text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly => {}
            },
            BUILTIN_PASTE_TEXT_MENU_ID
                if menu.mode == text_copy_fallback::BuiltinTextContextMenuMode::Editable =>
            {
                let _ = self.try_dispatch_command_to_mounted_widget(
                    menu.target_key,
                    &CommandId::new(unbound_input::builtin_commands::TEXT_PASTE),
                    unbound_input::TriggerPhase::Press,
                );
            }
            BUILTIN_SELECT_ALL_MENU_ID => match menu.mode {
                text_copy_fallback::BuiltinTextContextMenuMode::Editable => {
                    let _ = self.try_dispatch_command_to_mounted_widget(
                        menu.target_key,
                        &CommandId::new(unbound_input::builtin_commands::TEXT_SELECT_ALL),
                        unbound_input::TriggerPhase::Press,
                    );
                }
                text_copy_fallback::BuiltinTextContextMenuMode::Selectable => {
                    let _ = self.selectable_widget_select_all(menu.target_key);
                }
                text_copy_fallback::BuiltinTextContextMenuMode::CopyOnly
                | text_copy_fallback::BuiltinTextContextMenuMode::SystemOnly => {}
            },
            unbound_devtools::BUILTIN_COPY_SCREENSHOT_MENU_ID => {
                let origin = self.last_right_click_pos.unwrap_or(menu.anchor);
                let _ = self.request_context_menu_screenshot_at(origin);
            }
            unbound_devtools::DEVTOOLS_INSPECT_CONTEXT_MENU_ID => {
                let origin = self.last_right_click_pos.unwrap_or(menu.anchor);
                let _ = self.inspect_at(origin);
            }
            _ => {}
        }
    }

    /// 将命中的主热区键或 `sub_hits` 合成键解析为已挂载的 `UiWidget` 宿主键。
    fn resolve_mounted_widget_key(&self, key: u64) -> Option<u64> {
        self.resolve_mounted_widget_route(key)
            .map(|route| route.host_key)
    }

    pub(crate) fn dispatch_outcome(&mut self, event: AppEvent) -> EventOutcome {
        crate::crash::GLOBAL_FLIGHT_RECORDER.set_phase(crate::crash::FlightFramePhase::Event);
        self.ctx.modifiers = self.current_modifiers;
        self.ctx.pointer_propagation_stopped = false;
        let mut widget_dirty = DirtyFlags::NONE;
        let mut widget_consumed = false;
        let mut widget_gesture_absorbed = false;
        let mut ime_absorbed = false;
        let mut nav_context_menu_absorbed = false;
        let mut select_disabled_absorbed = false;
        let mut select_committed_stop_propagation = false;
        let mut ime_commit_notify: Option<String> = None;
        let mut pending_widget_intent: Option<(u64, Option<u64>, unbound_widgets::WidgetIntent)> =
            None;
        match &event {
            AppEvent::NodePointerEnter { node, .. } => {
                if self
                    .icon_motions
                    .on_node_pointer_enter(*node, self.ctx.motion_policy)
                {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::NodePointerLeave { node } => {
                if self
                    .icon_motions
                    .on_node_pointer_leave(*node, self.ctx.motion_policy)
                {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerMove { pos, hovered } => {
                // `TabsDesc` 在发射阶段已通过 `ctx.hovered` 与子热区键独立驱动悬停反馈，
                // 此处跳过以避免重复触发或干扰既有标签页悬停语义。
                let current_widget = (*hovered)
                    .and_then(|key| self.resolve_mounted_widget_key(key))
                    .filter(|key| {
                        self.mounted_widgets.get(key).is_some_and(|(_, widget)| {
                            !widget.as_any().is::<unbound_widgets::TabsDesc>()
                        })
                    });

                // 指针离开上一次悬停的已挂载控件时，向旧控件补发一次位于其矩形外的
                // `PointerMove`，确保内部子项悬停态被及时清理（即使新目标在几何上遮挡旧矩形）。
                if let Some(prev_key) = self.last_hovered_widget {
                    if Some(prev_key) != current_widget {
                        if let Some((prev_rect, prev_widget)) =
                            self.mounted_widgets.get(&prev_key).cloned()
                        {
                            if !prev_widget.as_any().is::<unbound_widgets::TabsDesc>() {
                                let leave_pos = if prev_rect.contains_point(*pos) {
                                    Vec2::new(prev_rect.origin.x - 1.0, prev_rect.origin.y - 1.0)
                                } else {
                                    *pos
                                };
                                let w_evt = unbound_widgets::WidgetInputEvent::PointerMove {
                                    pos: leave_pos,
                                };
                                let mut store = self.widget_state.borrow_mut();
                                let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(prev_key)
                                    .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                                    .with_modifiers(self.current_pointer_modifiers());
                                let changed = prev_widget
                                    .reduce_erased(
                                        prev_key,
                                        prev_rect,
                                        &w_evt,
                                        &reduce_ctx,
                                        &mut store,
                                    )
                                    .is_consumed();
                                drop(store);
                                if changed {
                                    if self.sync_form_binding(prev_key) {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                    }
                                }
                            }
                        }
                    }
                }
                self.last_hovered_widget = current_widget;

                if let Some(target_key) = current_widget {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&target_key).cloned() {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerMove { pos: *pos };
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(target_key)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let changed = widget
                            .reduce_erased(target_key, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            if self.sync_form_binding(target_key) {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                        }
                    }
                }
            }
            AppEvent::Click { node, .. } => match self.handle_select_option_click(*node) {
                SelectOptionClickOutcome::Committed => {
                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                    // 命中可用选项后保持 `widget_consumed = false`，确保事件始终可达宿主
                    // `reduce()` 与 `select_action` / `SettingsActionDecoder`；同时在宿主归约后
                    // 阻断向弹层容器冒泡，防止父容器误收该选项点击事件。
                    select_committed_stop_propagation = true;
                }
                SelectOptionClickOutcome::BlockedDisabled => {
                    widget_consumed = true;
                    select_disabled_absorbed = true;
                }
                SelectOptionClickOutcome::NotHandled => {
                    if self.handle_path_picker_dropdown_click(*node)
                        || self.trigger_managed_path_picker_browse(*node)
                        || self
                            .resolve_mounted_widget_key(*node)
                            .and_then(|owner| self.mounted_widgets.get(&owner))
                            .is_some_and(|(_, widget)| {
                                widget.as_any().is::<unbound_widgets::SelectDesc>()
                            })
                    {
                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        widget_consumed = true;
                    }
                }
            },
            AppEvent::PathPickerDialogCompleted { key, path } => {
                let append_subdir = self.in_flight_path_pickers.remove(key).flatten();
                let browse_key = unbound_widgets::PathPickerDesc::browse_key(*key);
                let input_key = unbound_widgets::PathPickerDesc::input_key(*key);
                // 对话框关闭后无论确认或取消均将焦点归还至触发源（浏览按钮）。
                self.ctx.request_focus = Some((browse_key, FocusCause::Programmatic));
                if let Some(selected) = path {
                    let raw = selected.to_string_lossy();
                    let mut final_path = unbound_widgets::normalize_path_input(&raw);
                    if let Some(subdir) = append_subdir {
                        final_path =
                            unbound_widgets::append_subdir_if_missing(&final_path, &subdir);
                    }
                    self.ctx.set_text_input_value(input_key, final_path.clone());
                    let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(*key);
                    {
                        let mut store = self.widget_state.borrow_mut();
                        let runtime_state =
                            store.entry::<crate::path_picker_dialog::PathPickerRuntimeState>(*key);
                        runtime_state.last_committed = Some(final_path.clone());
                        let comp =
                            store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
                        let record_history = self
                            .path_picker_descs
                            .get(key)
                            .is_none_or(|d| d.record_history);
                        if record_history {
                            if let Some(desc) = self.path_picker_descs.get(key) {
                                comp.push_history(desc, final_path.clone());
                            } else {
                                comp.search
                                    .push_history(final_path.clone(), final_path.clone());
                            }
                        }
                    }
                    self.persist_path_picker_history(*key, dropdown_key);
                    let _ = self.sync_form_binding(input_key);
                    let _ = self.form_bindings.apply_commit(
                        input_key,
                        &mut *self.state as &mut dyn Any,
                        &WidgetValue::Text(final_path),
                    );
                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                } else {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PathCompletionReady {
                key,
                query_seq,
                query,
                suggestions,
            } => {
                // `query_seq` 防乱序：仅接受序号不小于当前缓存的异步结果，丢弃过期响应。
                let is_fresh = self
                    .path_completion_cache
                    .get(key)
                    .is_none_or(|(prev_seq, _, _)| *query_seq >= *prev_seq);
                if is_fresh {
                    self.path_completion_cache
                        .insert(*key, (*query_seq, query.clone(), suggestions.clone()));
                    let dropdown_key = unbound_widgets::PathPickerDesc::dropdown_key(*key);
                    let updated_desc = self.path_picker_descs.get_mut(key).map(|desc| {
                        desc.completion_suggestions = suggestions.clone();
                        desc.clone()
                    });
                    let mut store = self.widget_state.borrow_mut();
                    let comp =
                        store.entry::<unbound_widgets::PathPickerCompletionState>(dropdown_key);
                    comp.search.query_seq = comp.search.query_seq.max(*query_seq);
                    if let Some(desc) = updated_desc.as_ref() {
                        comp.on_completions_updated(desc);
                    } else if !suggestions.is_empty() && comp.search.focused {
                        comp.dropdown_open = true;
                    }
                    self.force_rebuild = true;
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerDown {
                target: None,
                button,
                ..
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                if self.clear_pressed_key_session() {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                if self.focus.active_modal_scope().is_none() && self.focus.focused().is_some() {
                    let changed = self.focus.blur();
                    self.sync_focus_context();
                    if let Some(fc) = changed {
                        widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                    }
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                } else if self.focus.visual_active() {
                    let changed = self.focus.focused().and_then(|cur| {
                        let tree = self.collector.focus_tree();
                        self.focus
                            .request_focus_in_tree(tree, cur, FocusCause::Pointer)
                    });
                    self.sync_focus_context();
                    if let Some(fc) = changed {
                        widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                    }
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerDown {
                pos,
                target: Some(target_key),
                button,
                click_count,
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                if self
                    .icon_motions
                    .on_node_press(*target_key, self.ctx.motion_policy)
                {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                if self.clear_pressed_key_session() {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                let focus_target = self
                    .resolve_mounted_widget_key(*target_key)
                    .filter(|owner| {
                        *owner != *target_key
                            && self.mounted_widgets.get(owner).is_some_and(|(_, w)| {
                                w.as_any().is::<unbound_widgets::SearchBoxDesc>()
                            })
                    })
                    .unwrap_or(*target_key);
                let focus_fid = FocusId::new(focus_target);
                let in_toast_overlay = self.is_node_in_toast_overlay(*target_key);
                let tree = self.collector.focus_tree();
                let blocked_by_modal_trap = self.focus.active_modal_scope().is_some()
                    && !self.focus.is_allowed_by_trap(tree, focus_fid);
                // 遵循 ADR-0131 / ADR-0150：`OverlayKind::Toast` 非阻断通道禁止抢焦，
                // 且点击 Toast 内不可聚焦区域时禁止触发 `focus.blur()`。
                if !in_toast_overlay {
                    if tree.is_focusable(focus_fid) {
                        // 强制校验模态焦点陷阱，彻底封堵指针点击穿透模态陷阱。
                        if !blocked_by_modal_trap {
                            let prev_visual = self.focus.visual_active();
                            let changed = self.focus.request_focus_in_tree(
                                tree,
                                focus_fid,
                                FocusCause::Pointer,
                            );
                            if changed.is_some() || self.focus.visual_active() != prev_visual {
                                self.sync_focus_context();
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            if let Some(fc) = changed {
                                widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                            }
                        }
                    } else {
                        let focusable_ancestor = self
                            .ancestors_of(*target_key)
                            .into_iter()
                            .find_map(|ancestor| {
                                let ancestor_fid = FocusId::new(ancestor);
                                if tree.is_focusable(ancestor_fid) {
                                    return Some(ancestor_fid);
                                }
                                let resolved = self
                                    .resolve_mounted_widget_key(ancestor)
                                    .unwrap_or(ancestor);
                                let resolved_fid = FocusId::new(resolved);
                                tree.is_focusable(resolved_fid).then_some(resolved_fid)
                            });
                        if let Some(ancestor_fid) = focusable_ancestor {
                            let ancestor_allowed = self.focus.active_modal_scope().is_none()
                                || self.focus.is_allowed_by_trap(tree, ancestor_fid);
                            if ancestor_allowed {
                                let prev_visual = self.focus.visual_active();
                                let changed = self.focus.request_focus_in_tree(
                                    tree,
                                    ancestor_fid,
                                    FocusCause::Pointer,
                                );
                                if changed.is_some() || self.focus.visual_active() != prev_visual {
                                    self.sync_focus_context();
                                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                }
                                if let Some(fc) = changed {
                                    widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                                }
                            }
                        } else if self.focus.active_modal_scope().is_none()
                            && self.focus.focused().is_some()
                        {
                            let changed = self.focus.blur();
                            self.sync_focus_context();
                            if let Some(fc) = changed {
                                widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                            }
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        } else if self.focus.visual_active() {
                            let changed = self.focus.focused().and_then(|cur| {
                                self.focus
                                    .request_focus_in_tree(tree, cur, FocusCause::Pointer)
                            });
                            self.sync_focus_context();
                            if let Some(fc) = changed {
                                widget_dirty = widget_dirty.merge(self.emit_focus_changed(fc));
                            }
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                    }
                }
                if !blocked_by_modal_trap {
                    if let Some(owner_key) = self.resolve_mounted_widget_key(*target_key) {
                        if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                        {
                            if widget.accepts_pointer_button_erased(*button) {
                                let w_evt = unbound_widgets::WidgetInputEvent::PointerDown {
                                    pos: *pos,
                                    button: *button,
                                    click_count: *click_count,
                                    shift: self.current_modifiers.shift,
                                };
                                let mut store = self.widget_state.borrow_mut();
                                let sub_key = (*target_key != owner_key).then_some(*target_key);
                                let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                                    .with_sub_key(sub_key)
                                    .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                                    .with_modifiers(self.current_pointer_modifiers());
                                let reduce_outcome = widget.reduce_erased(
                                    owner_key,
                                    rect,
                                    &w_evt,
                                    &reduce_ctx,
                                    &mut store,
                                );
                                let changed = reduce_outcome.is_consumed();
                                let pending_copy = Self::take_widget_pending_clipboard_copy(
                                    widget.as_ref(),
                                    owner_key,
                                    &mut store,
                                );
                                drop(store);
                                if let Some(copy_text) = pending_copy {
                                    self.ctx.clipboard_set(&copy_text);
                                }
                                if reduce_outcome.absorbs_gesture() {
                                    self.pointer_gesture_absorption
                                        .begin_widget(owner_key, *button);
                                    widget_gesture_absorbed = true;
                                }
                                if changed {
                                    let is_split_pane = self.is_split_widget_key(owner_key);
                                    if reduce_outcome.absorbs_gesture() || is_split_pane {
                                        self.force_rebuild = true;
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else if self.sync_form_binding(owner_key) {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                    }
                                    widget_consumed = true;
                                }
                            }
                        }
                    }
                }
            }
            AppEvent::DragStart { node, pos, button } => {
                let resolved_node = self.resolve_mounted_widget_key(*node).unwrap_or(*node);
                let is_split_dragging =
                    *button == PointerButton::Left && self.is_split_widget_dragging(resolved_node);
                if is_split_dragging {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&resolved_node).cloned()
                    {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerDrag { pos: *pos };
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(resolved_node)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let changed = widget
                            .reduce_erased(resolved_node, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            self.force_rebuild = true;
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            widget_consumed = true;
                        }
                    }
                } else if let Some(owner_key) = self.resolve_mounted_widget_key(*node)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                    && widget.accepts_pointer_button_erased(*button)
                {
                    let w_evt = unbound_widgets::WidgetInputEvent::PointerDrag { pos: *pos };
                    let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                        .with_sub_key((*node != owner_key).then_some(*node))
                        .with_modifiers(self.current_pointer_modifiers());
                    let mut store = self.widget_state.borrow_mut();
                    let changed = widget
                        .reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store)
                        .is_consumed();
                    drop(store);
                    if changed {
                        if self.sync_form_binding(owner_key) {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        } else {
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                        widget_consumed = true;
                    }
                }
            }
            AppEvent::Drag { node, pos, .. } => {
                if let Some(owner_key) = self.resolve_mounted_widget_key(*node) {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                        && self
                            .active_pointer_down_button
                            .is_none_or(|btn| widget.accepts_pointer_button_erased(btn))
                    {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerDrag { pos: *pos };
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                            .with_sub_key((*node != owner_key).then_some(*node))
                            .with_modifiers(self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let changed = widget
                            .reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            let is_split_pane = {
                                let store = self.widget_state.borrow();
                                store
                                    .get::<unbound_widgets::SplitPaneState>(owner_key)
                                    .is_some()
                                    || store
                                        .get::<unbound_widgets::SplitterBarState>(owner_key)
                                        .is_some()
                            };
                            if is_split_pane {
                                self.force_rebuild = true;
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else if self.sync_form_binding(owner_key) {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            widget_consumed = true;
                        }
                    }
                }
            }
            AppEvent::PointerCancel { target } => {
                if self.icon_motions.on_release_all(self.ctx.motion_policy) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                let cancel_targets: Vec<u64> = if let Some(target_key) = target {
                    self.resolve_mounted_widget_key(*target_key)
                        .into_iter()
                        .collect()
                } else {
                    self.mounted_widgets
                        .iter()
                        .filter_map(|(&k, (_, w))| w.claims_pointer_drag_erased().then_some(k))
                        .collect()
                };
                let w_evt = unbound_widgets::WidgetInputEvent::PointerCancel;
                for owner_key in cancel_targets {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned() {
                        let sub_key = target.filter(|&tk| tk != owner_key);
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                            .with_sub_key(sub_key)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let changed = widget
                            .reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store)
                            .is_consumed();
                        drop(store);
                        if changed {
                            self.force_rebuild = true;
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        }
                    }
                }
            }
            AppEvent::PointerUp {
                target: None,
                button,
                ..
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                if self.icon_motions.on_release_all(self.ctx.motion_policy) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
            }
            AppEvent::PointerUp {
                pos,
                target: Some(target_key),
                button,
            } if !matches!(*button, PointerButton::Back | PointerButton::Forward) => {
                let target_released = self
                    .icon_motions
                    .on_node_release(*target_key, self.ctx.motion_policy);
                let others_released = self.icon_motions.on_release_all(self.ctx.motion_policy);
                if target_released || others_released {
                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                }
                if let Some(owner_key) = self.resolve_mounted_widget_key(*target_key) {
                    if let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                        && widget.accepts_pointer_button_erased(*button)
                    {
                        let w_evt = unbound_widgets::WidgetInputEvent::PointerUp {
                            pos: *pos,
                            button: *button,
                        };
                        let sub_key = (*target_key != owner_key).then_some(*target_key);
                        let reduce_ctx = unbound_widgets::WidgetReduceCtx::new(owner_key)
                            .with_sub_key(sub_key)
                            .with_now_ms((self.time.max(0.0) * 1000.0).round() as u64)
                            .with_modifiers(self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_outcome =
                            widget.reduce_erased(owner_key, rect, &w_evt, &reduce_ctx, &mut store);
                        let changed = reduce_outcome.is_consumed();
                        drop(store);
                        if changed {
                            let is_split_pane = {
                                let store = self.widget_state.borrow();
                                store
                                    .get::<unbound_widgets::SplitPaneState>(owner_key)
                                    .is_some()
                                    || store
                                        .get::<unbound_widgets::SplitterBarState>(owner_key)
                                        .is_some()
                            };
                            if is_split_pane {
                                self.force_rebuild = true;
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else if self.sync_form_binding(owner_key) {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            widget_consumed = true;
                        }
                    }
                }
            }
            AppEvent::Wheel {
                delta,
                target: Some(target_key),
                ..
            } => {
                if let Some(route) = self.resolve_mounted_widget_route(*target_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let w_evt = unbound_widgets::WidgetInputEvent::Wheel { delta: *delta };
                    let reduce_ctx =
                        route.to_reduce_ctx_with_modifiers(false, self.current_pointer_modifiers());
                    let mut store = self.widget_state.borrow_mut();
                    let reduce_outcome =
                        widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
                    drop(store);
                    let consumed = reduce_outcome.is_consumed();
                    if let Some(intent) = reduce_outcome.intent {
                        pending_widget_intent =
                            Some((route.host_key, route.active_sub_key, intent));
                    }
                    if consumed {
                        if pending_widget_intent.is_none() && self.sync_form_binding(route.host_key)
                        {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        } else {
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                        widget_consumed = true;
                    }
                }
            }
            AppEvent::Text { text } => {
                if let Some(focused_key) = self.ctx.focused_raw()
                    && let Some(route) = self.resolve_mounted_widget_route(focused_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let w_evt = unbound_widgets::WidgetInputEvent::TextInput(text.clone());
                    let reduce_ctx =
                        route.to_reduce_ctx_with_modifiers(false, self.current_pointer_modifiers());
                    let mut store = self.widget_state.borrow_mut();
                    let reduce_outcome =
                        widget.reduce_erased(route.host_key, rect, &w_evt, &reduce_ctx, &mut store);
                    drop(store);
                    let consumed = reduce_outcome.is_consumed();
                    if let Some(intent) = reduce_outcome.intent {
                        pending_widget_intent =
                            Some((route.host_key, route.active_sub_key, intent));
                    }
                    if consumed {
                        if self.path_picker_inputs.contains_key(&route.host_key) {
                            self.on_path_picker_text_changed(route.host_key);
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        }
                        if pending_widget_intent.is_none() && self.sync_form_binding(route.host_key)
                        {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        } else {
                            widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        }
                        widget_consumed = true;
                    }
                }
            }
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                // 兼容直接调用 `runtime.dispatch(AppEvent::Key(Escape))` 的路径：
                // 正常键盘入口已由 `OverlayManager::handle_escape` 统一退栈并短路。
                if *pressed && *key == AppKey::Escape && self.cancel_active_panel_stack_drag() {
                    self.force_rebuild = true;
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                }
                if *pressed
                    && *key == AppKey::Escape
                    && (self.external_drag_hover_active
                        || self.managed_external_drag_hud.is_some()
                        || self.pending_path_picker_drop.is_some())
                {
                    widget_dirty = widget_dirty.merge(self.cancel_external_drag_session());
                    widget_consumed = true;
                }
                if *pressed && *key == AppKey::Escape && self.builtin_text_context_menu.is_some() {
                    self.builtin_text_context_menu = None;
                    self.force_rebuild = true;
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                }
                if *pressed && *key == AppKey::Escape && !self.active_select_popups.is_empty() {
                    let top_modal = self.overlays.top_modal_node();
                    let candidate_idx = self
                        .active_select_popups
                        .iter()
                        .enumerate()
                        .filter(|(_, popup)| {
                            top_modal.is_none_or(|modal_key| {
                                let popup_key = select_popup_key(popup.select_key);
                                self.is_key_in_overlay_subtree(popup.select_key, modal_key)
                                    || self.is_key_in_overlay_subtree(popup_key, modal_key)
                            })
                        })
                        .max_by_key(|(idx, popup)| {
                            let popup_key = select_popup_key(popup.select_key);
                            let z = self
                                .resolve_node_overlay_info(popup_key)
                                .or_else(|| self.resolve_node_overlay_info(popup.select_key))
                                .map_or(0, |(_, _, z)| z);
                            (z, *idx)
                        })
                        .map(|(idx, _)| idx);
                    if let Some(idx) = candidate_idx {
                        let popup = self.active_select_popups.remove(idx);
                        let mut store = self.widget_state.borrow_mut();
                        let st = store.entry::<unbound_widgets::SelectState>(popup.select_key);
                        st.close();
                        drop(store);
                        let popup_key = select_popup_key(popup.select_key);
                        self.dismissed_select_popups.insert(popup_key);
                        self.overlays.unregister_layer_overlay(popup_key);
                        self.sync_overlay_context();
                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                        widget_consumed = true;
                    }
                }
                // 仅当目标节点自身持有键盘焦点时才把 KeyDown/KeyUp 透明路由至宿主 mounted_widgets，
                // 防止子区域方向键冒泡经过外层容器（如 SplitPane）时误触发分隔条尺寸调节。
                if let Some(focused_target) =
                    self.ctx.event_target.or_else(|| self.ctx.focused_raw())
                    && self.ctx.is_focused(focused_target)
                    && let Some(route) = self.resolve_mounted_widget_route(focused_target)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let target_key = route.host_key;
                    if !*pressed {
                        let chord = key.chord(*modifiers);
                        let w_evt = unbound_widgets::WidgetInputEvent::KeyUp(chord);
                        let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                            false,
                            Self::pointer_modifiers_from(*modifiers),
                        );
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_outcome =
                            widget.reduce_erased(target_key, rect, &w_evt, &reduce_ctx, &mut store);
                        drop(store);
                        let consumed = reduce_outcome.is_consumed();
                        if let Some(intent) = reduce_outcome.intent {
                            pending_widget_intent =
                                Some((target_key, route.active_sub_key, intent));
                        }
                        if consumed {
                            if pending_widget_intent.is_none() && self.sync_form_binding(target_key)
                            {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                            }
                            widget_consumed = true;
                        }
                    } else {
                        let mut clipboard_handled = false;
                        if keyboard_dispatch::is_path_picker_browse_activation_key(*key, *modifiers)
                            && (self.trigger_managed_path_picker_browse(focused_target)
                                || (target_key != focused_target
                                    && self.trigger_managed_path_picker_browse(target_key)))
                        {
                            widget_consumed = true;
                            clipboard_handled = true;
                        } else if self.try_handle_path_picker_completion_key(
                            focused_target,
                            *key,
                            *modifiers,
                        ) {
                            widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            widget_consumed = true;
                            clipboard_handled = true;
                        }
                        if !clipboard_handled
                            && self.ctx.event_target.is_none()
                            && !self.shortcut_engine.bindings().is_empty()
                            && !self.ctx.ime_preedit_active
                            && !crate::input_arbiter::InputArbiter::is_l0_widget_command_blocked(
                                self.ctx.is_text_input_active(),
                                self.ctx.ime_preedit_active,
                                *key,
                                *modifiers,
                            )
                        {
                            let active_stack = self.collect_active_shortcut_context_stack();
                            let ctx_refs = active_stack.context_names();
                            let input_chord = InputChord::from(key.chord(*modifiers));
                            let shortcut_event = ShortcutInputEvent::Press {
                                chord: input_chord,
                                position: self.ctx.pointer,
                                now: self.time,
                            };
                            let matches = self.shortcut_engine.process(shortcut_event, &ctx_refs);
                            for m in matches {
                                let w_evt = unbound_widgets::WidgetInputEvent::Command {
                                    id: m.action,
                                    phase: m.phase,
                                };
                                let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                                    self.ctx.is_key_repeat(),
                                    Self::pointer_modifiers_from(*modifiers),
                                );
                                let mut store = self.widget_state.borrow_mut();
                                let reduce_outcome = widget.reduce_erased(
                                    target_key,
                                    rect,
                                    &w_evt,
                                    &reduce_ctx,
                                    &mut store,
                                );
                                let pending_copy = Self::take_widget_pending_clipboard_copy(
                                    widget.as_ref(),
                                    target_key,
                                    &mut store,
                                );
                                drop(store);
                                if let Some(copy_text) = pending_copy {
                                    self.ctx.clipboard_set(&copy_text);
                                }
                                let consumed = reduce_outcome.is_consumed();
                                if let Some(intent) = reduce_outcome.intent {
                                    pending_widget_intent =
                                        Some((target_key, route.active_sub_key, intent));
                                }
                                if consumed {
                                    widget_dirty = widget_dirty
                                        .merge(self.drain_panel_stack_header_action(target_key));
                                    if pending_widget_intent.is_none()
                                        && self.sync_form_binding(target_key)
                                    {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                    } else {
                                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                    }
                                    widget_consumed = true;
                                    clipboard_handled = true;
                                    break;
                                }
                            }
                        }
                        if !clipboard_handled {
                            let chord = key.chord(*modifiers);
                            let w_evt = unbound_widgets::WidgetInputEvent::KeyDown(chord);
                            let reduce_ctx = route.to_reduce_ctx_with_modifiers(
                                self.ctx.is_key_repeat(),
                                Self::pointer_modifiers_from(*modifiers),
                            );
                            let mut store = self.widget_state.borrow_mut();
                            let reduce_outcome = widget.reduce_erased(
                                target_key,
                                rect,
                                &w_evt,
                                &reduce_ctx,
                                &mut store,
                            );
                            let changed = reduce_outcome.is_consumed();
                            if let Some(intent) = reduce_outcome.intent {
                                pending_widget_intent =
                                    Some((target_key, route.active_sub_key, intent));
                            }
                            let pending_copy = Self::take_widget_pending_clipboard_copy(
                                widget.as_ref(),
                                target_key,
                                &mut store,
                            );
                            let pending_submit =
                                widget.as_any().is::<unbound_widgets::TextInputDesc>()
                                    && store
                                        .get_mut::<unbound_widgets::TextEditState>(target_key)
                                        .is_some_and(
                                            unbound_widgets::TextEditState::take_pending_submit,
                                        );
                            drop(store);
                            if let Some(copy_text) = pending_copy {
                                self.ctx.clipboard_set(&copy_text);
                            }
                            if pending_submit {
                                if self.commit_text_input(target_key, true) {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                } else {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                }
                                widget_consumed = true;
                            } else if changed {
                                if matches!(*key, AppKey::Backspace | AppKey::Delete)
                                    && self.path_picker_inputs.contains_key(&target_key)
                                {
                                    self.on_path_picker_text_changed(target_key);
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                }
                                widget_dirty = widget_dirty
                                    .merge(self.drain_panel_stack_header_action(target_key));
                                if pending_widget_intent.is_none()
                                    && self.sync_form_binding(target_key)
                                {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                                } else {
                                    widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                }
                                widget_consumed = true;
                            }
                        }
                    }
                }
            }
            AppEvent::Ime { update } => {
                // IME 更新优先经复合子键路由交给聚焦的已挂载文本控件；控件消费后不再转交应用层，
                // 保证同一次提交在整条链路上只有一个消费者。
                if let Some(focused_key) = self.ctx.focused_raw()
                    && let Some(route) = self.resolve_mounted_widget_route(focused_key)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&route.host_key).cloned()
                {
                    let w_evt = if update.cancelled {
                        Some(unbound_widgets::WidgetInputEvent::ImeCancel)
                    } else if let Some(commit) = &update.commit {
                        Some(unbound_widgets::WidgetInputEvent::ImeCommit(commit.clone()))
                    } else if update.enabled || !update.preedit.is_empty() {
                        Some(unbound_widgets::WidgetInputEvent::ImePreedit {
                            text: update.preedit.clone(),
                            cursor: update.cursor_range.map(|(start, _)| start),
                        })
                    } else {
                        None
                    };
                    if let Some(w_evt) = w_evt {
                        let reduce_ctx = route
                            .to_reduce_ctx_with_modifiers(false, self.current_pointer_modifiers());
                        let mut store = self.widget_state.borrow_mut();
                        let reduce_outcome = widget.reduce_erased(
                            route.host_key,
                            rect,
                            &w_evt,
                            &reduce_ctx,
                            &mut store,
                        );
                        drop(store);
                        let consumed = reduce_outcome.is_consumed();
                        if let Some(intent) = reduce_outcome.intent {
                            pending_widget_intent =
                                Some((route.host_key, route.active_sub_key, intent));
                        }
                        if consumed {
                            if pending_widget_intent.is_none()
                                && self.sync_form_binding(route.host_key)
                            {
                                widget_dirty = widget_dirty.merge(DirtyFlags::ALL);
                            } else {
                                widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                                if let Some(commit) = &update.commit {
                                    ime_commit_notify = Some(commit.clone());
                                }
                            }
                            widget_consumed = true;
                            ime_absorbed = true;
                        }
                    }
                }
            }
            AppEvent::ContextMenuAction { menu, path } => {
                if self.try_handle_panel_stack_context_menu_action(*menu, path) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                    nav_context_menu_absorbed = true;
                }
            }
            AppEvent::OverlayDismissed { node } => {
                if self.try_dismiss_panel_stack_context_menu(*node) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                }
            }
            AppEvent::ContextMenu { node, pos } => {
                if self.try_open_panel_stack_context_menu(*node, *pos) {
                    widget_dirty = widget_dirty.merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
                    widget_consumed = true;
                    nav_context_menu_absorbed = true;
                } else if let Some(owner_key) = self.resolve_mounted_widget_key(*node)
                    && let Some((rect, widget)) = self.mounted_widgets.get(&owner_key).cloned()
                    && let Some(nav_desc) = widget
                        .as_any()
                        .downcast_ref::<unbound_widgets::NavigationViewDesc>()
                {
                    let mut laid = nav_desc.clone();
                    laid.rect = rect;
                    let mut store = self.widget_state.borrow_mut();
                    let opened = if let Some(nav_state) =
                        store.get_mut::<unbound_widgets::NavigationViewState>(owner_key)
                    {
                        nav_state.sync_viewport(&laid, rect.width());
                        let layout = laid.compute_layout(nav_state);
                        nav_state.handle_context_menu(&laid, &layout, *pos)
                    } else {
                        false
                    };
                    drop(store);
                    if opened {
                        widget_dirty = widget_dirty.merge(DirtyFlags::PAINT);
                        widget_consumed = true;
                        nav_context_menu_absorbed = true;
                    }
                }
            }
            _ => {}
        }

        self.ctx.widget_consumed = widget_consumed;
        let escape_absorbed = widget_consumed
            && matches!(
                event,
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                }
            );
        let text_absorbed = widget_consumed && matches!(event, AppEvent::Text { .. });
        let mut outcome = if ime_absorbed {
            // 遵循 ADR-0011：已被控件消费的 `AppEvent::Ime` 不再转发给应用层，
            // 但未绑定 `form_bindings` 的 IME 提交需以 `AppEvent::Text`（且 `is_widget_consumed() == true`）
            // 通知应用层，使依赖 `ctx.sync_text` 的宿主能够与普通文本输入对称地即时同步。
            if let Some(text) = ime_commit_notify {
                self.app
                    .reduce(&mut self.state, AppEvent::Text { text }, &mut self.ctx)
            } else {
                EventOutcome::new(widget_dirty)
            }
        } else if widget_gesture_absorbed
            || escape_absorbed
            || text_absorbed
            || nav_context_menu_absorbed
            || select_disabled_absorbed
        {
            // 已被自闭环控件强吸收的指针手势、内部控件消费的 `Escape` / `AppEvent::Text`、
            // `NavigationView` 排序右键菜单或被拦截的下拉禁用选项点击立即吸收，
            // 跳过 `Application::reduce` 兜底并阻断冒泡。
            EventOutcome::stopping(widget_dirty)
        } else {
            self.app.reduce(&mut self.state, event, &mut self.ctx)
        };
        self.ctx.widget_consumed = false;
        outcome.dirty = outcome.dirty.merge(widget_dirty);
        if outcome.dirty.contains(DirtyFlags::LAYOUT)
            && !self.active_preview_capture_targets.is_empty()
        {
            self.preview_targets_stale_this_frame = true;
        }
        if widget_consumed
            || select_committed_stop_propagation
            || core::mem::take(&mut self.ctx.pointer_propagation_stopped)
        {
            outcome.propagation = Propagation::Stop;
        }
        if let Some((intent_host, intent_sub, intent)) = pending_widget_intent {
            let intent_dirty = self.dispatch_widget_intent(intent_host, intent_sub, intent);
            outcome.dirty = outcome.dirty.merge(intent_dirty);
        }
        if let Some(backdrop) = self.ctx.pending_backdrop.take() {
            self.backdrop_intent = AppearanceIntent::Material(backdrop);
        }
        if let Some(strength) = self.ctx.pending_backdrop_strength.take() {
            self.backdrop_strength = strength;
        }
        if let Some((key, cause)) = self.ctx.request_focus.take() {
            self.last_programmatic_focus_key = (cause == FocusCause::Programmatic).then_some(key);
            let fid = FocusId::new(key);
            let tree = self.collector.focus_tree();
            if tree.is_focusable(fid) && self.focus.is_allowed_by_trap(tree, fid) {
                let changed = self.focus.request_focus_in_tree(tree, fid, cause);
                self.pending_focus_request = None;
                self.sync_focus_context();
                if let Some(fc) = changed {
                    let host_dirty = self.emit_focus_changed(fc);
                    outcome.dirty = outcome.dirty.merge(host_dirty);
                }
            } else {
                // 目标节点尚未进入当前帧焦点树（例如刚切出的弹窗或延迟挂载控件），
                // 写入 `FocusManager::request_focus` 并在本帧/下一帧 `reconcile` 时兑现。
                self.focus.request_focus(fid, cause);
                self.pending_focus_request = Some((key, cause));
            }
        }
        if core::mem::take(&mut self.ctx.request_blur) {
            let changed = self.focus.blur();
            self.pending_focus_request = None;
            self.sync_focus_context();
            if let Some(fc) = changed {
                let host_dirty = self.emit_focus_changed(fc);
                outcome.dirty = outcome.dirty.merge(host_dirty);
            }
        }
        if let Some(backwards) = self.ctx.pending_landmark_cycle.take() {
            match self.focus.handle_f6(self.collector.focus_tree(), backwards) {
                F6Result::Moved(fc) => {
                    self.record_perf_monitor_return_focus(fc.from, fc.to);
                    if let Some(next_fid) = fc.to {
                        self.request_bring_into_view(next_fid.raw());
                    }
                    self.sync_focus_context();
                    let host_dirty = self.emit_focus_changed(fc);
                    outcome.dirty = outcome
                        .dirty
                        .merge(DirtyFlags::LAYOUT | DirtyFlags::PAINT | host_dirty);
                }
                F6Result::Consumed | F6Result::PassThrough => {}
            }
        }
        self.sync_edge_autoscroll_request();
        if let Some(target) = self.ctx.request_bring_into_view.take() {
            self.request_bring_into_view(target);
        }
        self.sync_marquee_drag_request();
        if core::mem::take(&mut self.ctx.request_cancel_drag) {
            self.ctx.request_capture = None;
            self.clear_edge_autoscroll();
            let _ = self.cancel_marquee_select();
            let _ = self.cancel_item_reorder();
            let _ = self.cancel_data_drag();
            let cancelled = self.router.cancel();
            self.sync_router_context();
            if let Some(ev) = cancelled {
                let extra = self.reduce_pointer(ev);
                outcome.dirty = outcome.dirty.merge(extra);
            }
        }
        if let Some(capture_req) = self.ctx.request_capture.take() {
            let evicted = match capture_req {
                CaptureRequest::Grab(node) => self.router.grab_capture(node),
                CaptureRequest::Release => self.router.release_capture(),
            };
            self.sync_router_context();
            if let Some(ev) = evicted {
                let extra = self.reduce_pointer(ev);
                outcome.dirty = outcome.dirty.merge(extra);
            }
        }
        self.sync_focus_context();
        self.collect_timer_requests();
        self.collect_custom_viewport_requests();
        self.mark(outcome.dirty);
        outcome
    }

    pub(crate) fn mark(&mut self, flags: DirtyFlags) {
        self.dirty = self.dirty.merge(flags);
        if flags != DirtyFlags::NONE {
            self.only_builtin_anim_dirty = false;
        }
        if flags.needs_rebuild() {
            self.force_rebuild = true;
        }
    }

    /// 沿逻辑父链收集与 `receive_ancestor_hover` 对称的同层按压冒泡祖先节点（严格尊重 `STOP_POINTER_BUBBLE` 与浮层边界）。
    fn pressed_ancestors_for(&self, pressed: Option<u64>) -> ([u64; 8], u8) {
        let mut out = [0u64; 8];
        let Some(pressed_key) = pressed else {
            return (out, 0);
        };
        if unbound_devtools::is_devtools_key(pressed_key) {
            return (out, 0);
        }
        let mut len = 0usize;
        for ancestor in self.ancestors_of(pressed_key).into_iter().skip(1) {
            if len >= out.len() {
                break;
            }
            if unbound_devtools::is_devtools_key(ancestor) {
                continue;
            }
            let opted_in = self
                .node_keys
                .get(&ancestor)
                .copied()
                .or_else(|| self.world.find_key(ancestor))
                .and_then(|id| self.world.get(id))
                .is_some_and(|data| data.desc.has(NodeFlags::RECEIVE_ANCESTOR_HOVER));
            if opted_in {
                out[len] = ancestor;
                len += 1;
            }
        }
        (out, len as u8)
    }

    pub(crate) fn sync_router_context(&mut self) {
        self.sync_pointer_cooldown_from_context();
        self.sync_drag_guard_config_from_context();
        if let Some(session) = self.auto_scroll {
            self.ctx.hovered = None;
            self.ctx.hovered_ancestors.clear();
            self.ctx.pressed = None;
            self.ctx.pressed_ancestors.clear();
            self.ctx.cursor =
                auto_scroll_cursor::auto_scroll_cursor_kind(session.axes, session.direction);
            return;
        }
        if self.inspector.enabled() {
            let dock = self.inspector.devtools().dock;
            if dock.is_docked() {
                if self.inspector.devtools().resizing {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = None;
                    self.ctx.pressed_ancestors.clear();
                    self.ctx.cursor = match dock {
                        unbound_devtools::DevToolsDockSide::Right
                        | unbound_devtools::DevToolsDockSide::Left => {
                            unbound_widgets::splitter_cursor(
                                unbound_widgets::ScrollAxis::Horizontal,
                            )
                        }
                        unbound_devtools::DevToolsDockSide::Bottom => {
                            unbound_widgets::splitter_cursor(unbound_widgets::ScrollAxis::Vertical)
                        }
                        unbound_devtools::DevToolsDockSide::Undocked => CursorKind::Default,
                    };
                    return;
                }
                if self.inspector.splitter_drag_origin().is_some() {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = None;
                    self.ctx.pressed_ancestors.clear();
                    let active_panel = self.inspector.devtools().active_panel;
                    let horizontal_split = if active_panel == unbound_devtools::DevToolsPanel::Vram
                    {
                        let layout = self.devtools_layout();
                        layout.splitter_rect.size.x <= layout.splitter_rect.size.y
                    } else {
                        dock.is_horizontal_split()
                    };
                    self.ctx.cursor = unbound_widgets::splitter_cursor(if horizontal_split {
                        unbound_widgets::ScrollAxis::Horizontal
                    } else {
                        unbound_widgets::ScrollAxis::Vertical
                    });
                    return;
                }
                if self
                    .inspector
                    .devtools()
                    .text_selection
                    .is_some_and(|sel| sel.dragging)
                {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.cursor = CursorKind::Text;
                    return;
                }
                let pos = self.ctx.pointer + self.devtools_content_viewport().origin;
                let layout = self.devtools_layout();
                let hit_devtools = self.devtools_hit_at(pos);
                let in_panel = hit_devtools.is_some() || layout.panel_rect.contains_point(pos);
                if in_panel {
                    self.ctx.hovered = None;
                    self.ctx.hovered_ancestors.clear();
                    self.ctx.pressed = self.router.pointer().pressed();
                    self.ctx.cursor =
                        hit_devtools.map_or(CursorKind::Default, |(_, cursor)| cursor);
                    return;
                }
            }
            if self.inspector.devtools().pick_mode.is_active() {
                self.ctx.hovered = None;
                self.ctx.hovered_ancestors.clear();
                self.ctx.pressed = None;
                self.ctx.pressed_ancestors.clear();
                self.ctx.cursor = CursorKind::Crosshair;
                return;
            }
        }
        self.ctx.hovered = self
            .router
            .hover()
            .filter(|&k| !unbound_devtools::is_devtools_key(k));
        self.ctx.hovered_ancestors.clear();
        self.ctx.hovered_ancestors.extend(
            self.router
                .hovered_ancestors()
                .iter()
                .copied()
                .filter(|&k| !unbound_devtools::is_devtools_key(k)),
        );
        self.ctx.pressed = self.effective_pressed_node();
        let (pressed_ancestors, pressed_ancestors_len) =
            self.pressed_ancestors_for(self.ctx.pressed);
        self.ctx.pressed_ancestors.clear();
        self.ctx
            .pressed_ancestors
            .extend_from_slice(&pressed_ancestors[..usize::from(pressed_ancestors_len)]);
        if let Some(resize_cursor) = self.popup_resize_session.active_cursor() {
            self.app_cursor_override = Some(resize_cursor);
            self.ctx.cursor = resize_cursor;
        } else {
            self.ctx.cursor = self
                .app_cursor_override
                .unwrap_or_else(|| self.router.cursor());
        }
    }

    /// 在布局发射完成、图元定稿前对 `FocusTree` 执行帧内调和与 `PendingFocus` 兑现。
    ///
    /// 返回 `true` 表示焦点发生变更（需要触发同帧 `DirtyFlags::PAINT` 收敛重绘）。
    /// 请求在本次布局求解完成后，沿祖先链自内向外将目标节点滚动进入安全可见视口。
    pub fn request_bring_into_view(&mut self, target: u64) {
        self.pending_bring_into_view = Some(keyboard_dispatch::BringIntoViewRequest::new(target));
        self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// 在布局求解与 `finalize_scroll_areas_and_overlays` 之后执行待处理的嵌套 `BringIntoView`。
    ///
    /// 返回 `true` 表示至少有一个祖先 `ScrollableArea` 产生了有效滚动位移，需要触发同帧重排收敛。
    fn process_pending_bring_into_view(&mut self) -> bool {
        let Some(req) = self.pending_bring_into_view.take() else {
            return false;
        };
        let Some(target_rect) = self
            .widget_rect(req.target)
            .or_else(|| self.collector.semantics.get(req.target).map(|n| n.bounds))
        else {
            return false;
        };
        let ancestor_targets = self.ancestor_scroll_targets_inner_to_outer(req.target);
        if ancestor_targets.is_empty() {
            return false;
        }
        let layers: Vec<(keyboard_dispatch::NestedScrollLayer, Option<f64>)> = {
            let store = self.widget_state.borrow();
            ancestor_targets
                .iter()
                .map(|target| match target {
                    crate::runtime::scroll::ScrollTarget::Physical(area) => {
                        let current_offset = store
                            .get::<unbound_widgets::ScrollState>(area.id)
                            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset);
                        let max_x = if area.axis.horizontal() {
                            (area.content_size.x - area.viewport.size.x).max(0.0)
                        } else {
                            0.0
                        };
                        let max_y = if area.axis.vertical() {
                            (area.content_size.y - area.viewport.size.y).max(0.0)
                        } else {
                            0.0
                        };
                        (
                            keyboard_dispatch::NestedScrollLayer {
                                viewport: area.viewport,
                                sticky_insets: area.sticky_insets,
                                current_offset,
                                max_offset: Vec2::new(max_x, max_y),
                            },
                            None,
                        )
                    }
                    crate::runtime::scroll::ScrollTarget::Logical(area) => {
                        let max_scroll_px = target.logical_max_scroll_px().unwrap_or(0.0);
                        if max_scroll_px <= 0.5 {
                            return (
                                keyboard_dispatch::NestedScrollLayer {
                                    viewport: area.viewport,
                                    sticky_insets: unbound_abi::Edges::ZERO,
                                    current_offset: Vec2::ZERO,
                                    max_offset: Vec2::ZERO,
                                },
                                None,
                            );
                        }
                        // 以局部 headroom 窗口传入 f32 求解器，避免超大逻辑空间（viewport_fraction = 1e-9）下
                        // `current_offset + delta` 发生 f32 精度吞没。
                        let before = (area.scroll_ratio.clamp(0.0, 1.0) * max_scroll_px)
                            .min(1_000_000.0) as f32;
                        let after = ((1.0 - area.scroll_ratio.clamp(0.0, 1.0)) * max_scroll_px)
                            .min(1_000_000.0) as f32;
                        let (cur, max) = match area.axis {
                            unbound_widgets::ScrollbarAxis::Horizontal => {
                                (Vec2::new(before, 0.0), Vec2::new(before + after, 0.0))
                            }
                            unbound_widgets::ScrollbarAxis::Vertical => {
                                (Vec2::new(0.0, before), Vec2::new(0.0, before + after))
                            }
                        };
                        (
                            keyboard_dispatch::NestedScrollLayer {
                                viewport: area.viewport,
                                sticky_insets: unbound_abi::Edges::ZERO,
                                current_offset: cur,
                                max_offset: max,
                            },
                            Some(max_scroll_px),
                        )
                    }
                })
                .collect()
        };
        let layer_geoms: Vec<keyboard_dispatch::NestedScrollLayer> =
            layers.iter().map(|(l, _)| *l).collect();
        let deltas = keyboard_dispatch::compute_nested_bring_into_view_deltas(
            target_rect,
            req.margin,
            &layer_geoms,
        );
        let mut moved_any = false;
        for ((target, (layer, logical_max_px)), delta) in
            ancestor_targets.iter().zip(layers.iter()).zip(deltas)
        {
            if delta.length() <= 0.01 {
                continue;
            }
            match target {
                crate::runtime::scroll::ScrollTarget::Physical(area) => {
                    let area_id = area.id;
                    let next_offset = layer.current_offset + delta;
                    self.scroll_persistence.cancel_on_user_interrupt(area_id);
                    let desc = area.to_scroll_view_desc();
                    let after_offset = {
                        let mut store = self.widget_state.borrow_mut();
                        let state = store.use_state_or_init::<unbound_widgets::ScrollState>(
                            area_id,
                            unbound_widgets::ScrollState::new,
                        );
                        let before = state.offset();
                        state.jump_to(&desc, next_offset);
                        let after = state.offset();
                        ((after - before).length() > 0.01).then_some(after)
                    };
                    if let Some(after) = after_offset {
                        moved_any = true;
                        self.force_rebuild = true;
                        let _ = self.dispatch(AppEvent::ScrollChanged {
                            target: area_id,
                            offset: after,
                        });
                    }
                }
                crate::runtime::scroll::ScrollTarget::Logical(area) => {
                    let Some(max_px) = *logical_max_px else {
                        continue;
                    };
                    let axis_delta = match area.axis {
                        unbound_widgets::ScrollbarAxis::Horizontal => f64::from(delta.x),
                        unbound_widgets::ScrollbarAxis::Vertical => f64::from(delta.y),
                    };
                    let next_ratio = (area.scroll_ratio + axis_delta / max_px).clamp(0.0, 1.0);
                    if (next_ratio - area.scroll_ratio).abs() <= 1e-12 {
                        continue;
                    }
                    self.scroll_persistence.cancel_on_user_interrupt(area.id);
                    self.scroll_persistence
                        .record_live_logical_ratio(area.id, next_ratio);
                    if let Some(st) = self
                        .widget_state
                        .borrow_mut()
                        .get_mut::<unbound_widgets::LogicalScrollbar>(area.id)
                    {
                        st.set_scroll_ratio(next_ratio);
                    }
                    moved_any = true;
                    self.force_rebuild = true;
                    let _ = self.dispatch(AppEvent::LogicalScrollRatioChanged {
                        target: area.id,
                        axis: area.axis,
                        ratio: next_ratio,
                        source: crate::LogicalScrollSource::BringIntoView,
                    });
                }
            }
        }
        if moved_any {
            self.mark(DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        moved_any
    }

    /// 同帧将 `FocusManager::active_descendant()` 与 `OverlayManager::top_modal_node()` 同步至 `Semantics`。
    pub(crate) fn sync_a11y_projection(&mut self) {
        let current_ad = self
            .focus
            .active_descendant()
            .map(|(host, desc)| (host.raw(), desc.raw()));
        if self.last_projected_active_descendant != current_ad {
            if let Some((prev_host, _)) = self.last_projected_active_descendant
                && current_ad.map(|(host, _)| host) != Some(prev_host)
            {
                self.collector
                    .semantics
                    .set_active_descendant(prev_host, None);
            }
            self.last_projected_active_descendant = current_ad;
            if let Some((host, desc)) = current_ad {
                self.collector
                    .semantics
                    .set_active_descendant(host, Some(desc));
                self.pending_bring_into_view =
                    Some(keyboard_dispatch::BringIntoViewRequest::new(desc));
            }
        } else if let Some((host, desc)) = current_ad {
            self.collector
                .semantics
                .set_active_descendant(host, Some(desc));
        }

        let top_modal = self.overlays.top_modal_node();
        if let Some(modal_key) = top_modal {
            if self.collector.semantics.get(modal_key).is_none() {
                let bounds = self
                    .overlays
                    .stack()
                    .entries()
                    .iter()
                    .rev()
                    .find(|entry| entry.node == modal_key)
                    .map_or(
                        Rect::new(0.0, 0.0, self.ctx.viewport.x, self.ctx.viewport.y),
                        |entry| entry.bounds,
                    );
                let mut modal_node = unbound_a11y::A11yNode::new(Role::Dialog, "Modal", bounds);
                modal_node.modal = true;
                self.collector.semantics.upsert(modal_key, modal_node);
            } else {
                self.collector.semantics.retain_frame_key(modal_key);
            }
            let sem_root = self.collector.semantics.root();
            let root_children: Vec<u64> = self.collector.semantics.children_of(sem_root).to_vec();
            for child_id in root_children {
                if child_id != modal_key && self.is_node_descendant_of_overlay(child_id, modal_key)
                {
                    self.collector.semantics.reparent(child_id, modal_key);
                }
            }
        }
        self.collector.semantics.set_active_modal_root(top_modal);
    }

    /// 判断指定 `UiWorld` 节点当前是否构成活跃的 Portal / 浮层边界。
    ///
    /// 已被 `OverlayManager` 或 `Select` 弹层关闭、但尚未在下一帧重建出树的旧节点不再视为活跃边界。
    fn is_active_portal_boundary(&self, key: u64, id: NodeId) -> bool {
        if self
            .overlays
            .stack()
            .visible_entries()
            .any(|entry| entry.node == key)
        {
            return true;
        }
        if key != 0
            && (self.overlays.is_dismissed(key) || self.dismissed_select_popups.contains(&key))
        {
            return false;
        }
        self.world
            .get(id)
            .is_some_and(|data| data.desc.has(NodeFlags::PORTAL_ROOT))
    }

    /// 同步当前帧已挂载的内置交互控件键集合（含子热区归属键）至 `self.ctx`。
    fn sync_mounted_widgets_context(&mut self) {
        let mut keys = self.ctx.mounted_widget_keys.borrow_mut();
        keys.clear();
        keys.extend(self.mounted_widgets.keys().copied());
        for (&sub_key, &owner_key) in &self.hit_owners {
            if self.mounted_widgets.contains_key(&owner_key) {
                keys.insert(sub_key);
            }
        }
    }

    /// 同步上一帧布局树具名节点的父键映射（含子热区归属，跨 `PORTAL` 截断）至 `self.ctx`。
    fn sync_layout_parents_context(&mut self) {
        let mut parents = self.ctx.layout_parent_keys.borrow_mut();
        parents.clear();
        let mut rects = self.ctx.layout_widget_rects.borrow_mut();
        rects.clear();
        for (&key, &node_id) in &self.node_keys {
            if key == 0 {
                continue;
            }
            let Some(node) = self.world.get(node_id) else {
                continue;
            };
            rects.insert(key, node.world_rect);
            if node.state.contains(unbound_world::NodeState::PORTAL) {
                continue;
            }
            let mut cur = node.parent;
            let mut prev = node_id;
            let mut steps = 0usize;
            while cur != prev && steps < 256 {
                let Some(anc) = self.world.get(cur) else {
                    break;
                };
                if anc.desc.key != 0 && anc.desc.key != key {
                    parents.insert(key, anc.desc.key);
                    break;
                }
                if anc.state.contains(unbound_world::NodeState::PORTAL) {
                    break;
                }
                prev = cur;
                cur = anc.parent;
                steps += 1;
            }
        }
        for (&sub_key, &owner_key) in &self.hit_owners {
            if sub_key != 0 && owner_key != 0 && sub_key != owner_key {
                parents.entry(sub_key).or_insert(owner_key);
            }
        }
    }
}

/// 将 GPU `AtlasSet` 当前各已分配页的实际尺寸同步给任意 [`unbound_icons::IconAtlas`]。
///
/// 统一供主窗口、多窗口、离屏测试与独立 DevTools 窗口在渲染提交完成后调用，
/// 确保读取到 `record_pending_uploads_inner` 实际完成阶梯扩容后的真实页尺寸。
pub(crate) fn sync_icon_atlas_page_sizes_from(
    icon_atlas: &mut unbound_icons::IconAtlas,
    atlases: &unbound_gpu::atlas::AtlasSet,
) {
    for layer in 0..atlases.r8.layers() {
        if let Some(size) = atlases.r8.page_size(layer) {
            icon_atlas.sync_page_size(unbound_icons::IconAtlasFormat::R8, layer, size);
        }
    }
    for layer in 0..atlases.rgba.layers() {
        if let Some(size) = atlases.rgba.page_size(layer) {
            icon_atlas.sync_page_size(unbound_icons::IconAtlasFormat::Rgba8, layer, size);
        }
    }
}
