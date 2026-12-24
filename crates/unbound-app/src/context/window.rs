//! lang-allow: 中文注释与文档
//! `AppContext` 的 `window` 域方法实现。

use crate::AppContext;
use crate::AppEvent;
use crate::AppEventSender;
use crate::AppKey;
use crate::CaptureRequest;
use crate::DataDragRequest;
use crate::DragProxyContent;
use crate::ItemReorderDragRequest;
use crate::MarqueeDragRequest;
use crate::Modifiers;
use crate::SharedAppWaker;
use crate::TabHitTarget;
use crate::TreeViewScrollSync;
use crate::ViewportPassOp;
use crate::WindowClosePolicy;
use crate::WindowCommand;
use crate::canvas_camera::CanvasCamera2D;
use crate::clipboard_screenshot::ContextMenuScreenshotPolicy;
use crate::compute_title_bar_safe_insets;
use crate::date_time::DateTimeFormatSettings;
use crate::date_time::ResolvedDateTimeFormat;
use crate::default_frame_pacing_telemetry;
use crate::i18n::I18nBundle;
use crate::i18n::LayoutDirection;
use crate::i18n::Locale;
use crate::multi_window::WindowGeometry;
use crate::scale_osd;
use crate::scale_osd::ScaleOsdButton;
use crate::scale_osd::ScaleOsdConfig;
use crate::scale_osd::ScaleOsdFrame;
use crate::scheduler::TimerRequest;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::tray::ManagedTrayHost;
use crate::tray::TrayCustomMenuRequest;
use crate::tray::TrayMenuPresentationOutcome;
use crate::tray::TrayMenuPresentationPolicy;
use crate::tray::TrayMenuRequestId;
use crossbeam_channel::Sender;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use std::cell::Cell;
use std::cell::RefCell;
use std::cell::RefMut;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use unbound_abi::Edges;
use unbound_input::CursorKind;
use unbound_input::CustomCursorId;
use unbound_input::FocusVisualPolicy;
use unbound_input::TextInputMode;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_platform::WindowBackdropMaterial;
use unbound_platform::WindowRegion;
use unbound_platform::{ClipboardProvider, MemoryClipboard};
use unbound_theme::ThemeKind;
use unbound_widgets::PerformanceMonitorCorner;
use unbound_widgets::PerformanceSnapshot;
use unbound_workspace::ActiveDragKind;
use unbound_workspace::DragConflict;
use unbound_workspace::DragGuardPhase;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DropEffect;
use unbound_workspace::GlobalDragState;

impl AppContext {
    /// 运行期更新当前窗口的双预算帧率节拍与呈现同步配置（单窗作用域，不隐式跨窗广播）。
    ///
    /// 若 `present_sync_mode` 发生变化，运行器将于下一帧触发干净的 Swapchain 重建；
    /// 其余参数变更零重建即时生效。
    pub fn set_frame_pacing_config(&mut self, config: unbound_platform::FramePacingConfig) {
        self.frame_pacing_config = config;
        self.pending_frame_pacing_config = Some(config);
    }

    /// 返回当前生效或最近请求的帧率节拍配置。
    #[must_use]
    pub const fn frame_pacing_config(&self) -> unbound_platform::FramePacingConfig {
        self.frame_pacing_config
    }

    /// 低频逃生口：显式声明当前正处于无 OS 输入事件驱动的延迟敏感交互态（如松手合成惯性首段或异步交互帧）。
    ///
    /// 常规鼠标点击、拖拽、滚轮、键盘长按及有效悬停标脏已由框架自动加速，无需业务代码手工打点。
    /// 运行器将其同步至当前窗口的 `FramePacer::note_interaction(now)`，刷新低延迟交互短尾窗口。
    pub fn notify_interactive(&mut self) {
        self.pending_interactive_notify = true;
    }

    /// 返回当前窗口只读帧率节拍遥测快照。
    #[must_use]
    pub const fn frame_pacing_telemetry(&self) -> unbound_platform::FramePacingTelemetry {
        self.frame_pacing_telemetry
    }

    /// Returns the read-only frame headroom snapshot for the current window.
    #[must_use]
    pub const fn frame_headroom(&self) -> unbound_platform::FrameHeadroomSnapshot {
        self.frame_headroom
    }

    /// 取出应用排队的帧率节拍配置变更（由运行器消费）。
    pub(crate) fn take_pending_frame_pacing_config(
        &mut self,
    ) -> Option<unbound_platform::FramePacingConfig> {
        self.pending_frame_pacing_config.take()
    }

    /// 取出并重置应用排队的主动交互声明标志（由运行器消费）。
    pub fn take_pending_interactive_notify(&mut self) -> bool {
        core::mem::take(&mut self.pending_interactive_notify)
    }

    /// 将当前窗口的实时帧率节拍遥测快照单向同步至应用上下文。
    pub(crate) fn sync_frame_pacing_telemetry(
        &mut self,
        telemetry: unbound_platform::FramePacingTelemetry,
    ) {
        self.frame_pacing_telemetry = telemetry;
    }

    /// Synchronizes the current window's frame headroom snapshot into the application context.
    pub(crate) fn sync_frame_headroom(
        &mut self,
        headroom: unbound_platform::FrameHeadroomSnapshot,
    ) {
        self.frame_headroom = headroom;
    }

    /// 窗口初始化时同步初始帧率节拍配置镜像（不覆写应用在初始化期已排队的新配置）。
    pub(crate) fn sync_initial_frame_pacing_config(
        &mut self,
        config: unbound_platform::FramePacingConfig,
    ) {
        if self.pending_frame_pacing_config.is_none() {
            self.frame_pacing_config = config;
        }
    }

    /// 设置当前活跃的 2D 画布世界相机（供 `PassLayer::Canvas` 使用）。
    pub fn set_canvas_camera(&mut self, camera: Option<CanvasCamera2D>) {
        self.canvas_camera = camera;
    }

    /// 读取当前活跃的 2D 画布世界相机配置。
    #[must_use]
    pub const fn canvas_camera(&self) -> Option<CanvasCamera2D> {
        self.canvas_camera
    }

    /// 返回本帧主标题栏的实际逻辑高度（未注册标题栏时返回 `0.0`）。
    #[must_use]
    pub const fn title_bar_height(&self) -> f32 {
        self.active_title_bar_height
    }

    /// 返回本帧主标题栏窗口控制按钮组的实际逻辑宽度（无自定义标题栏或无可见三键时返回 `0.0`）。
    #[must_use]
    pub const fn caption_buttons_width(&self) -> f32 {
        self.active_caption_buttons_width
    }

    /// 返回当前主标题栏与系统三键的安全区内边距（自动感知 LTR/RTL 阅读方向）。
    ///
    /// - 无自定义标题栏时返回 [`Edges::ZERO`]；
    /// - LTR 下：`top = title_bar_height`，`right = caption_buttons_width`，`left = 0.0`，`bottom = 0.0`；
    /// - RTL 下：`top = title_bar_height`，`left = caption_buttons_width`，`right = 0.0`，`bottom = 0.0`。
    #[must_use]
    pub fn title_bar_safe_insets(&self) -> Edges {
        compute_title_bar_safe_insets(
            self.active_title_bar_height,
            self.active_caption_buttons_width,
            self.i18n.borrow().direction(),
        )
    }

    /// 返回当前窗口的逻辑像素视口矩形（与公开字段 [`Self::viewport`] 的宽高一致）。
    #[must_use]
    pub const fn viewport(&self) -> Rect {
        Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y)
    }

    /// 返回扣除自绘标题栏高度之后的内容区逻辑像素矩形。
    #[must_use]
    pub fn content_rect(&self) -> Rect {
        Rect::new(
            0.0,
            self.active_title_bar_height,
            self.viewport.x,
            (self.viewport.y - self.active_title_bar_height).max(0.0),
        )
    }

    /// 返回当前阅读布局方向（LTR / RTL）。
    #[must_use]
    pub fn layout_direction(&self) -> LayoutDirection {
        self.i18n.borrow().direction()
    }

    /// 设置当前阅读布局方向覆写（供 RTL 场景下同步标题栏安全区避让方向）。
    pub fn set_layout_direction(&mut self, direction: LayoutDirection) {
        self.i18n
            .borrow_mut()
            .set_rtl_override(Some(direction == LayoutDirection::Rtl));
    }

    /// 返回当前操作系统 DPI 缩放因子（等价于 [`Self::os_scale`]）。
    #[must_use]
    pub const fn scale(&self) -> f32 {
        self.os_scale
    }

    /// 返回当前全局 UI 逻辑缩放比例。
    #[must_use]
    pub const fn ui_scale(&self) -> f32 {
        self.ui_scale
    }

    /// 返回当前激活主题类型（Dark / Light / HighContrast）。
    #[must_use]
    pub const fn theme(&self) -> ThemeKind {
        self.theme
    }

    /// 切换目标主题并标记待重绘。
    pub fn set_theme(&mut self, theme: ThemeKind) {
        if self.theme != theme {
            self.theme = theme;
            self.pending_dirty.set(true);
        }
    }

    /// 在暗色与浅色主题间切换并标记待重绘。
    pub fn toggle_theme(&mut self) {
        let next = match self.theme {
            ThemeKind::Dark => ThemeKind::Light,
            ThemeKind::Light | ThemeKind::HighContrast => ThemeKind::Dark,
        };
        self.set_theme(next);
    }

    /// 返回当前原生窗口是否实际启用了半透明后景材质（如 Mica / Acrylic）。
    #[must_use]
    pub const fn is_backdrop_active(&self) -> bool {
        self.backdrop_active
    }

    /// 返回最近一次从操作系统收到的或显式覆盖的系统强调色。
    #[must_use]
    pub const fn system_accent(&self) -> Option<unbound_math::Color> {
        self.system_accent
    }

    /// 返回当前顶层窗口是否处于激活态（与键盘焦点解耦）。
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.window_active
    }

    /// 返回当前原生窗口是否处于最大化状态。
    #[must_use]
    pub const fn is_maximized(&self) -> bool {
        self.window_maximized
    }

    /// 查询操作系统剪贴板当前变更序列号（无副作用轻量只读查询）。
    #[must_use]
    pub fn clipboard_sequence_number(&self) -> u64 {
        unbound_platform::clipboard::SystemClipboard::sequence_number()
    }

    /// 取出并重置待消费的重绘请求标志（供适配器消费转为 `DirtyFlags::PAINT`）。
    #[must_use]
    pub fn take_pending_dirty(&self) -> bool {
        self.pending_dirty.replace(false)
    }

    /// 构造默认应用上下文（供测试与扩展设置系统 crate 复用）。
    #[must_use]
    pub fn new(viewport: Vec2) -> Self {
        let date_time_format_settings = DateTimeFormatSettings::default();
        let system_date_time_format = crate::date_time::probe_system_date_time_format();
        let resolved_date_time_format = ResolvedDateTimeFormat::resolve(
            date_time_format_settings,
            Locale::EnUs,
            system_date_time_format.clone(),
        );
        Self {
            viewport,
            theme: ThemeKind::Dark,
            follow_system_theme: true,
            performance_snapshot: PerformanceSnapshot::default(),
            frame_pacing_config: unbound_platform::FramePacingConfig::default(),
            pending_frame_pacing_config: None,
            pending_interactive_notify: false,
            frame_pacing_telemetry: default_frame_pacing_telemetry(),
            frame_headroom: unbound_platform::FrameHeadroomSnapshot::default_const(),
            pending_custom_metrics: Vec::new(),
            pending_clear_custom_metrics: false,
            pending_perf_visible: None,
            perf_monitor_visible: false,
            pending_perf_corner: None,
            pending_perf_click_through: None,
            pending_perf_hotkey: None,
            devtools_open: false,
            devtools_policy: unbound_devtools::DevToolsPolicy::Enabled,
            pending_devtools_policy: None,
            context_menu_screenshot_policy: ContextMenuScreenshotPolicy::default(),
            pending_context_menu_screenshot_policy: None,
            pending_devtools_toggle: false,
            pending_devtools_pick: false,
            pending_devtools_inspect_at: None,
            devtools_layout_snapshot: unbound_devtools::DevToolsState::new().layout_snapshot(),
            pending_devtools_layout_snapshot: None,
            preset: unbound_theme::ProductPreset::Win11,
            accent: unbound_theme::AccentBrand::Blue,
            custom_palettes: None,
            custom_palette_revision: 0,
            stashed_preset: None,
            stashed_accent: None,
            widget_style_defaults: None,
            system_accent: None,
            os_system_accent: unbound_platform::read_system_accent_color(),
            os_dark_mode: unbound_platform::system_prefers_dark_mode().unwrap_or(true),
            os_transparency_enabled: unbound_platform::system_prefers_transparency()
                .unwrap_or(true),
            follow_system_accent: true,
            motion_policy: unbound_anim::MotionPolicy::new(
                unbound_platform::prefers_reduced_motion(),
                1.0,
            ),
            loading_feedback_policy: unbound_theme::LoadingFeedbackPolicy::default(),
            theme_transition: unbound_theme::ThemeTransitionConfig::default(),
            theme_transition_remaining_secs: 0.0,
            window_maximized: false,
            window_focused: true,
            window_active: true,
            window_minimized: false,
            window_visible: true,
            window_always_on_top: false,
            window_backdrop: None,
            pending_backdrop: None,
            backdrop_strength: unbound_backdrop::DEFAULT_BACKDROP_STRENGTH,
            pending_backdrop_strength: None,
            backdrop_active: false,
            transparency_enabled: true,
            surface_style: unbound_theme::SurfaceStyle::Acrylic,
            corner_settings: unbound_theme::CornerSettings::default(),
            outline_settings: unbound_theme::OutlineSettings::default(),
            tab_sizing: unbound_theme::TabSizingSettings::default(),
            background_settings: unbound_theme::BackgroundSettings::default(),
            pending_corner_preference: None,
            active_title_bar_height: 0.0,
            active_caption_buttons_width: 0.0,
            window_fullscreen: false,
            window_occluded: false,
            supports_global_window_positioning:
                unbound_platform::FloatingWindowCapabilities::current_platform()
                    .supports_global_positioning,
            os_scale: 1.0,
            ui_scale: 1.0,
            physical_viewport: viewport,
            scale_osd_remaining: 0.0,
            scale_osd: scale_osd::ManagedScaleOsd::new(),
            i18n: Rc::new(RefCell::new(I18nBundle::with_locale(Locale::EnUs))),
            date_time_format_settings,
            system_date_time_format,
            resolved_date_time_format,
            cjk_family: None,
            ui_font_family: None,
            cjk_font_family: None,
            mono_font_family: None,
            font_scale: 1.0,
            focused_id: None,
            focus_visual_active: false,
            focus_visual_policy: FocusVisualPolicy::Auto,
            pending_focus_visual_policy: None,
            single_click_cooldown_ms: 0,
            pending_single_click_cooldown_ms: None,
            drag_guard_config: unbound_workspace::DragGuardConfig::default(),
            pending_drag_guard_config: None,
            focused_scope_ancestors: Vec::new(),
            focused_text_input_mode: TextInputMode::None,
            hovered: None,
            hovered_ancestors: Vec::new(),
            pressed: None,
            pressed_ancestors: Vec::new(),
            cursor: CursorKind::Pointer,
            pointer: Vec2::ZERO,
            modifiers: Modifiers::default(),
            time: 0.0,
            request_focus: None,
            request_blur: false,
            pending_landmark_cycle: None,
            request_cancel_drag: false,
            request_capture: None,
            edge_autoscroll: None,
            edge_autoscroll_request: None,
            active_drag_kind: ActiveDragKind::None,
            global_drag_state: GlobalDragState::new(),
            marquee_drag_request: None,
            item_reorder_drag_request: None,
            data_drag_requests: Vec::new(),
            last_drag_consumed_by_widget: false,
            request_bring_into_view: None,
            widget_state: Rc::new(RefCell::new(WidgetStateStore::new())),
            timer_requests: Vec::new(),
            timer_cancels: Vec::new(),
            timer_tokens: Rc::new(Cell::new(0)),
            async_sender: None,
            waker: SharedAppWaker::new(),
            scroll_consumed: Vec2::ZERO,
            event_target: None,
            key_repeat: false,
            clipboard: Rc::new(RefCell::new(Box::new(MemoryClipboard::new()))),
            text_settings: None,
            canvas_camera: None,
            pending_window_commands: Vec::new(),
            tab_close_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_add_requests: Rc::new(RefCell::new(FxHashSet::default())),
            tab_add_dropdown_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_list_dropdown_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_action_requests: Rc::new(RefCell::new(FxHashMap::default())),
            tab_context_targets: Rc::new(RefCell::new(FxHashMap::default())),
            context_menu_activated: Rc::new(RefCell::new(FxHashMap::default())),
            scroll_areas: Rc::new(RefCell::new(Vec::new())),
            logical_viewports: Rc::new(RefCell::new(Vec::new())),
            window_id: unbound_platform::WindowId(0),
            window_outer_bounds: unbound_platform::ScreenRect::new(
                0,
                0,
                viewport.x.round().max(1.0) as u32,
                viewport.y.round().max(1.0) as u32,
            ),
            window_normal_bounds: None,
            native_hwnd: None,
            monitor_id: None,
            ime_preedit_active: false,
            all_window_geometries: Arc::new(Vec::new()),
            monitor_work_areas: Arc::new(Vec::new()),
            dock_drop_enabled: true,
            scroll_commands: Vec::new(),
            tray_host: Rc::new(RefCell::new(ManagedTrayHost::new())),
            window_close_policy: WindowClosePolicy::default(),
            overlay_nodes: Rc::new(RefCell::new(FxHashSet::default())),
            overlay_rects: Rc::new(RefCell::new(Vec::new())),
            hover_preview_suppressed: false,
            mounted_widget_keys: Rc::new(RefCell::new(FxHashSet::default())),
            layout_parent_keys: Rc::new(RefCell::new(FxHashMap::default())),
            layout_widget_rects: Rc::new(RefCell::new(FxHashMap::default())),
            text_input_key_context: false,
            widget_consumed: false,
            pointer_propagation_stopped: false,
            custom_viewport_slots: FxHashMap::default(),
            pending_viewport_render_scales: Vec::new(),
            pending_viewport_pass_ops: Vec::new(),
            pending_dirty: Cell::new(false),
            animation_requested: Cell::new(false),
        }
    }

    /// 请求在下一帧应用新的文本渲染设置。
    pub fn set_text_settings(&mut self, settings: unbound_text::TextRenderSettings) {
        self.text_settings = Some(settings);
    }

    /// 替换剪贴板提供者（例如替换为 `SystemClipboard`）。
    pub fn set_clipboard(&mut self, provider: Box<dyn ClipboardProvider>) {
        *self.clipboard.borrow_mut() = provider;
    }

    /// 从当前激活的剪贴板提供者读取文本。
    #[must_use]
    pub fn clipboard_get(&self) -> Option<String> {
        self.clipboard.borrow_mut().read_text().ok().flatten()
    }

    /// 向当前激活的剪贴板提供者写入文本。
    pub fn clipboard_set(&self, text: &str) {
        let _ = self.clipboard.borrow_mut().write_text(text);
    }

    /// 清空当前激活的剪贴板提供者内容。
    pub fn clipboard_clear(&self) {
        let _ = self.clipboard.borrow_mut().clear();
    }

    /// 从当前激活的剪贴板提供者读取文本，并返回底层错误。
    pub fn try_clipboard_get(&self) -> Result<Option<String>, String> {
        self.clipboard
            .borrow_mut()
            .read_text()
            .map_err(|err| err.to_string())
    }

    /// 向当前激活的剪贴板提供者写入文本，并返回底层错误。
    pub fn try_clipboard_set(&self, text: &str) -> Result<(), String> {
        self.clipboard
            .borrow_mut()
            .write_text(text)
            .map_err(|err| err.to_string())
    }

    /// 清空当前激活的剪贴板提供者内容，并返回底层错误。
    pub fn try_clipboard_clear(&self) -> Result<(), String> {
        self.clipboard
            .borrow_mut()
            .clear()
            .map_err(|err| err.to_string())
    }

    /// 节点键对应的局部状态。
    ///
    /// 与视图层的 [`ViewBuilder::use_state`] 不同，此方法不会将键标记为已渲染：
    /// 事件处理器可读写控件状态而不必让已移除的控件继续存活。
    ///
    pub fn use_state<T: Default + Send + Sync + 'static>(&self, key: u64) -> RefMut<'_, T> {
        RefMut::map(self.widget_state.borrow_mut(), |store| store.entry(key))
    }

    /// 不可变借用控件状态存储。
    #[must_use]
    pub fn state_store(&self) -> core::cell::Ref<'_, WidgetStateStore> {
        self.widget_state.borrow()
    }

    /// 可变借用控件状态存储。
    pub fn state_store_mut(&self) -> RefMut<'_, WidgetStateStore> {
        self.widget_state.borrow_mut()
    }

    /// 返回当前窗口的只读原生句柄（Windows 下为 `HWND`，非 Windows 或无头模式为 `None`）。
    #[must_use]
    pub const fn native_hwnd(&self) -> Option<isize> {
        self.native_hwnd
    }

    /// 返回当前窗口所在显示器的只读标识（Windows 下为 `HMONITOR`，非 Windows 或无头模式为 `None`）。
    #[must_use]
    pub const fn monitor_id(&self) -> Option<u64> {
        self.monitor_id
    }

    /// 判断 `key` 当前是否处于悬停态（直接命中或通过同层祖先悬停冒泡点亮）。
    #[must_use]
    pub fn is_hovered(&self, key: u64) -> bool {
        self.hovered == Some(key) || self.hovered_ancestors.contains(&key)
    }

    /// 判断 `key` 当前是否处于按下态（直接命中或通过同层祖先交互冒泡点亮，尊重 `STOP_POINTER_BUBBLE`）。
    #[must_use]
    pub fn is_pressed(&self, key: u64) -> bool {
        self.pressed == Some(key) || self.pressed_ancestors.contains(&key)
    }

    /// 沿上一帧布局父链 O(depth) 回溯，判定当前顶层 `hovered` 节点是否严格落在 `root_key` 子树内。
    ///
    /// - `root_key == 0` 或 `hovered == None` 时返回 `false`；
    /// - `hovered == Some(root_key)` 视为命中子树自身，返回 `true`；
    /// - 跨越 `PORTAL` 边界的独立浮层节点不归属底层布局子树，返回 `false`。
    #[must_use]
    pub fn is_hovered_in_subtree(&self, root_key: u64) -> bool {
        if root_key == 0 {
            return false;
        }
        let Some(mut cur) = self.hovered else {
            return false;
        };
        if cur == root_key {
            return true;
        }
        let parents = self.layout_parent_keys.borrow();
        let mut steps = 0usize;
        while steps < 256 {
            let Some(&parent) = parents.get(&cur) else {
                return false;
            };
            if parent == root_key {
                return true;
            }
            if parent == cur {
                return false;
            }
            cur = parent;
            steps += 1;
        }
        false
    }

    /// 查询上一帧具名节点在视口坐标系下的布局矩形（未挂载时返回 `None`）。
    #[must_use]
    pub fn widget_rect(&self, key: u64) -> Option<Rect> {
        self.layout_widget_rects.borrow().get(&key).copied()
    }

    /// 查询指定树形视图中某可见行在最近一次标签塑形时是否发生文本截断（省略或视口裁剪）。
    #[must_use]
    pub fn is_tree_row_label_truncated(&self, tree_key: u64, row_key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<TreeViewScrollSync>(tree_key)
            .is_some_and(|sync| sync.truncated_row_labels.contains(&row_key))
    }

    /// 获取不可变借用的国际化资源包。
    #[must_use]
    pub fn i18n(&self) -> core::cell::Ref<'_, I18nBundle> {
        self.i18n.borrow()
    }

    /// 获取可变借用的国际化资源包（用于注册多语言词条或自定义回退）。
    pub fn i18n_mut(&mut self) -> RefMut<'_, I18nBundle> {
        self.i18n.borrow_mut()
    }

    /// 获取当前激活的标准语言区域枚举。
    #[must_use]
    pub fn locale(&self) -> Locale {
        self.i18n.borrow().active_locale_enum()
    }

    /// 切换当前激活的语言区域（支持传入 `"en-US"` / `"zh-CN"` 等标签）。
    pub fn set_locale(&mut self, locale: impl Into<String>) {
        self.i18n.borrow_mut().set_locale(locale);
        let _ = self.recompute_date_time_format();
    }

    /// 指定东亚文字使用的系统字体族。
    ///
    /// 传 `None` 表示按文本内容自动判定（假名 → 日文字体、谚文 → 韩文字体、
    /// 其余 → 中文字体）。给定语言标签更稳妥：繁体中文与简体中文的汉字字形
    /// 并不相同，仅凭字符无法区分。
    pub fn set_cjk_family(&mut self, family: Option<&'static str>) {
        self.cjk_family = family;
    }

    /// 按界面语言标签自动选定东亚字体族。
    pub fn set_cjk_family_for_locale(&mut self, tag: &str) {
        self.cjk_family = unbound_text::cjk_family_for_locale(tag);
    }

    /// 通过强类型 [`Locale`] 枚举切换当前激活的语言区域。
    pub fn set_locale_enum(&mut self, locale: Locale) {
        self.i18n.borrow_mut().set_locale_enum(locale);
        let _ = self.recompute_date_time_format();
    }

    /// 按键翻译文本，若未命中则回退至 fallback 语言或原键名。
    #[must_use]
    pub fn t(&self, key: &str) -> String {
        self.i18n.borrow().t(key).to_owned()
    }

    /// 按键与参数插值格式化本地化文本。
    #[must_use]
    pub fn t_args(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.borrow().format(key, args)
    }

    /// 设置产品主题风格与 10 套 OKLCH 品牌强调色。
    ///
    /// 当应用级自定义调色板处于激活态时，变更会被**暂存**而不会覆盖当前生效的自定义调色板；
    /// 清除自定义调色板后自动恢复生效。
    pub fn set_theme_preset(
        &mut self,
        preset: unbound_theme::ProductPreset,
        accent: unbound_theme::AccentBrand,
    ) {
        if self.custom_palettes.is_some() {
            self.stashed_preset = Some(preset);
            self.stashed_accent = Some(accent);
            return;
        }
        self.preset = preset;
        self.accent = accent;
    }

    /// 切换 OKLCH 品牌强调色。
    ///
    /// 当应用级自定义调色板处于激活态时，变更会被**暂存**而不会覆盖当前生效的自定义调色板；
    /// 清除自定义调色板后自动恢复生效。
    pub fn set_accent_brand(&mut self, accent: unbound_theme::AccentBrand) {
        if self.custom_palettes.is_some() {
            self.stashed_accent = Some(accent);
            return;
        }
        self.accent = accent;
    }

    /// 热注入成对的应用级自定义调色板（`Light` / `Dark`，可选 `HighContrast`）。
    ///
    /// 每次设置或更新均严格递增 [`Self::custom_palette_revision`] 并请求重绘，
    /// 优先级严格为 `HighContrast` > 自定义 `(Light, Dark)` > 框架预设（`ProductPreset` / `AccentBrand`）。
    pub fn set_custom_palettes(&mut self, palettes: unbound_theme::CustomPaletteSet) {
        self.custom_palettes = Some(palettes);
        self.custom_palette_revision = self.custom_palette_revision.wrapping_add(1);
        self.pending_dirty.set(true);
    }

    /// 清除应用级自定义调色板并恢复此前暂存的 `ProductPreset` / `AccentBrand` 变更（若有）。
    ///
    /// 若原本未设置自定义调色板则返回 `false`；清除成功时严格递增 [`Self::custom_palette_revision`]
    /// 并请求重绘。
    pub fn clear_custom_palettes(&mut self) -> bool {
        if self.custom_palettes.take().is_none() {
            return false;
        }
        self.custom_palette_revision = self.custom_palette_revision.wrapping_add(1);
        if let Some(preset) = self.stashed_preset.take() {
            self.preset = preset;
        }
        if let Some(accent) = self.stashed_accent.take() {
            self.accent = accent;
        }
        self.pending_dirty.set(true);
        true
    }

    /// 只读查询当前激活的应用级自定义调色板集合。
    #[must_use]
    pub fn custom_palettes(&self) -> Option<&unbound_theme::CustomPaletteSet> {
        self.custom_palettes.as_ref()
    }

    /// 只读查询自定义调色板单调递增修订号。
    #[must_use]
    pub const fn custom_palette_revision(&self) -> u64 {
        self.custom_palette_revision
    }

    /// 设置应用级扁平控件样式默认表（`Arc` 共享，稳态帧零分配）。
    pub fn set_widget_style_defaults(
        &mut self,
        defaults: Arc<unbound_widgets::WidgetStyleDefaults>,
    ) {
        self.widget_style_defaults = Some(defaults);
        self.pending_dirty.set(true);
    }

    /// 清除应用级控件样式默认表并完全回退 Fluent 2 内置常量。
    ///
    /// 若原本未设置则返回 `false`。
    pub fn clear_widget_style_defaults(&mut self) -> bool {
        if self.widget_style_defaults.take().is_none() {
            return false;
        }
        self.pending_dirty.set(true);
        true
    }

    /// 只读查询当前激活的应用级控件样式默认表。
    #[must_use]
    pub fn widget_style_defaults(&self) -> Option<&Arc<unbound_widgets::WidgetStyleDefaults>> {
        self.widget_style_defaults.as_ref()
    }

    /// 解析当前生效的完整 [`unbound_theme::ThemeSet`]（遵循 `HighContrast` > 自定义 > 预设优先级）。
    #[must_use]
    pub fn resolve_theme_set(&self) -> unbound_theme::ThemeSet {
        let base_set = unbound_theme::ThemeSet::for_product_with_system_accent(
            self.preset,
            self.accent,
            self.resolved_system_accent(),
        );
        if let Some(custom) = &self.custom_palettes {
            custom.resolve_theme_set(base_set.palette(ThemeKind::HighContrast))
        } else {
            base_set
        }
    }

    /// 解析当前主题模式下的只读有效调色板（含 [`unbound_theme::Token::custom`] 槽位与高对比度回退）。
    #[must_use]
    pub fn active_palette(&self) -> unbound_theme::Palette {
        let base_set = unbound_theme::ThemeSet::for_product_with_system_accent(
            self.preset,
            self.accent,
            self.resolved_system_accent(),
        );
        if let Some(custom) = &self.custom_palettes {
            custom
                .resolve_palette(self.theme, base_set.palette(ThemeKind::HighContrast))
                .clone()
        } else {
            base_set.palette(self.theme).clone()
        }
    }

    /// 显式设置或清除覆盖用的系统主题强调色。
    pub fn set_system_accent(&mut self, accent: Option<unbound_math::Color>) {
        self.system_accent = accent;
    }

    /// 设置是否跟随操作系统强调色（与显式覆盖 `system_accent` 解耦）。
    pub fn set_follow_system_accent(&mut self, follow: bool) {
        self.follow_system_accent = follow;
    }

    /// 只读查询当前是否跟随操作系统强调色（纯内存快照）。
    #[must_use]
    pub const fn follow_system_accent(&self) -> bool {
        self.follow_system_accent
    }

    /// 只读查询操作系统强调色内存快照（零注册表/IPC 同步 I/O）。
    #[must_use]
    pub const fn os_system_accent(&self) -> Option<unbound_math::Color> {
        self.os_system_accent
    }

    /// 只读查询操作系统深色模式内存快照（零注册表/IPC 同步 I/O）。
    #[must_use]
    pub const fn os_dark_mode(&self) -> bool {
        self.os_dark_mode
    }

    /// 只读查询操作系统透明效果开关内存快照（零注册表/IPC 同步 I/O）。
    #[must_use]
    pub const fn os_transparency_enabled(&self) -> bool {
        self.os_transparency_enabled
    }

    /// 解析当前生效的系统强调色（纯内存读取，零热路径同步 I/O）：
    /// 优先取显式覆盖 `system_accent`，其次在开启跟随且为默认 Win11 蓝色预设时取 `os_system_accent` 快照。
    #[must_use]
    pub fn resolved_system_accent(&self) -> Option<unbound_math::Color> {
        if let Some(color) = self.system_accent {
            return Some(color);
        }
        if self.follow_system_accent
            && self.preset == unbound_theme::ProductPreset::Win11
            && self.accent == unbound_theme::AccentBrand::Blue
        {
            self.os_system_accent
        } else {
            None
        }
    }

    /// 读取指定 `TextInputDesc` 或 `SearchBoxDesc` 控件键当前的文本内容。
    #[must_use]
    pub fn text_input_value(&self, key: u64) -> Option<String> {
        let store = self.widget_state.borrow();
        if let Some(st) = store.get::<unbound_widgets::TextEditState>(key) {
            Some(st.text().to_owned())
        } else {
            store
                .get::<unbound_widgets::SearchBoxState>(key)
                .map(|st| st.query().to_owned())
        }
    }

    /// 写入指定 `TextInputDesc` 或 `SearchBoxDesc` 控件键的文本内容。
    pub fn set_text_input_value(&self, key: u64, text: impl Into<String>) {
        let text = text.into();
        let mut store = self.widget_state.borrow_mut();
        if let Some(st) = store.get_mut::<unbound_widgets::SearchBoxState>(key) {
            if st.edit.text() != text {
                st.edit.set_text_preserving_cursor(&text);
                st.query_seq = st.query_seq.wrapping_add(1);
            }
        } else {
            store.insert_state(key, unbound_widgets::TextEditState::with_text(text));
        }
    }

    /// 读取指定 `SearchBoxDesc` 控件键当前的搜索词文本。
    #[must_use]
    pub fn search_box_value(&self, key: u64) -> Option<String> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::SearchBoxState>(key)
            .map(|st| st.query().to_owned())
    }

    /// 写入指定 `SearchBoxDesc` 控件键的搜索词文本。
    pub fn set_search_box_value(&self, key: u64, text: impl Into<String>) {
        let text = text.into();
        let mut store = self.widget_state.borrow_mut();
        let st = store.use_state_or_init::<unbound_widgets::SearchBoxState>(
            key,
            unbound_widgets::SearchBoxState::new,
        );
        if st.edit.text() != text {
            st.edit.set_text_preserving_cursor(&text);
            st.query_seq = st.query_seq.wrapping_add(1);
        }
    }

    /// 读取指定 `PathPickerDesc` 控件键当前的路径文本。
    #[must_use]
    pub fn path_picker_value(&self, key: u64) -> Option<String> {
        self.text_input_value(unbound_widgets::PathPickerDesc::input_key(key))
    }

    /// 写入指定 `PathPickerDesc` 控件键的路径文本。
    pub fn set_path_picker_value(&self, key: u64, path: impl Into<String>) {
        self.set_text_input_value(unbound_widgets::PathPickerDesc::input_key(key), path);
    }

    /// 若指定输入框当前持有键盘焦点且文本发生变化，将局部状态同步回字段。
    ///
    /// 返回 `true` 表示字段被修改。
    pub fn sync_text(&self, key: u64, field: &mut String) -> bool {
        if self.is_focused(key) {
            if let Some(txt) = self.text_input_value(key) {
                if *field != txt {
                    *field = txt;
                    return true;
                }
            }
        }
        false
    }

    /// 读取指定 `SelectDesc` 控件键当前选中的索引。
    #[must_use]
    pub fn select_index(&self, key: u64) -> Option<usize> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::SelectState>(key)
            .and_then(|st| st.selected)
    }

    /// 设置指定 `SelectDesc` 控件键的选中索引。
    pub fn set_select_index(&self, key: u64, selected: Option<usize>) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::SelectState>(key);
        st.selected = selected;
        st.highlighted = selected;
    }

    /// 查询指定 `SelectDesc` 控件键当前是否处于展开态。
    #[must_use]
    pub fn select_is_open(&self, key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::SelectState>(key)
            .is_some_and(|st| st.open)
    }

    /// 设置指定 `SelectDesc` 控件键的展开态。
    pub fn set_select_open(&self, key: u64, open: bool) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::SelectState>(key);
        st.open = open;
        if !open {
            st.highlighted = None;
        }
    }

    /// 切换指定 `SelectDesc` 控件键的展开态。
    pub fn toggle_select_open(&self, key: u64) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::SelectState>(key);
        st.toggle();
    }

    /// 读取指定 `SwitchDesc` 控件键当前的布尔开关状态。
    #[must_use]
    pub fn switch_value(&self, key: u64) -> Option<bool> {
        self.widget_state.borrow().get::<bool>(key).copied()
    }

    /// 设置指定 `SwitchDesc` 控件键的布尔开关状态。
    pub fn set_switch_value(&self, key: u64, on: bool) {
        self.widget_state.borrow_mut().insert_state(key, on);
    }

    /// 判定给定节点（或其子热区归属键）是否为当前已挂载的内置交互控件。
    ///
    /// 覆盖 `mounted_widgets` 中的全部交互控件（如 `SliderDesc`、`Checkbox`、`TextInput`、
    /// `Select`、`SplitPane` 等）及其子热区合成键。
    #[must_use]
    pub fn is_mounted_widget(&self, node: u64) -> bool {
        self.mounted_widget_keys.borrow().contains(&node)
    }

    /// 返回当前正在分发的事件是否已被框架内置挂载控件消费。
    ///
    /// 该标志仅在 `Application::reduce` 回调期间反映本次事件的内置控件消费状态，
    /// 回调返回后立即复位为 `false`，杜绝跨事件泄漏。
    #[must_use]
    pub const fn is_widget_consumed(&self) -> bool {
        self.widget_consumed
    }

    /// 读取指定 `SliderDesc` 控件键当前的浮点值。
    #[must_use]
    pub fn slider_value(&self, key: u64) -> Option<f32> {
        self.widget_state.borrow().get::<f32>(key).copied()
    }

    /// 设置指定 `SliderDesc` 控件键的浮点值。
    pub fn set_slider_value(&self, key: u64, value: f32) {
        self.widget_state.borrow_mut().insert_state(key, value);
    }

    /// 若指定滑块当前被按压/拖拽/聚焦且数值发生变化，将局部状态同步回字段。
    ///
    /// 返回 `true` 表示字段被修改。
    pub fn sync_slider(&self, key: u64, field: &mut f32) -> bool {
        if self.pressed == Some(key) || self.is_focused(key) {
            if let Some(val) = self.slider_value(key) {
                if (*field - val).abs() > f32::EPSILON {
                    *field = val;
                    return true;
                }
            }
        }
        false
    }

    /// 读取指定 `NumberInputDesc` 控件键当前的数值。
    #[must_use]
    pub fn number_input_value(&self, key: u64) -> Option<f64> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::NumberInputState>(key)
            .map(unbound_widgets::NumberInputState::value)
    }

    /// 设置指定 `NumberInputDesc` 控件键的数值。
    pub fn set_number_input_value(&self, key: u64, value: f64) {
        self.widget_state
            .borrow_mut()
            .insert_state(key, unbound_widgets::NumberInputState::new(value));
    }

    /// 读取指定 `TabsDesc` 控件键当前激活的标签索引。
    #[must_use]
    pub fn tab_active(&self, key: u64) -> Option<usize> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::TabsState>(key)
            .map(|st| st.active)
    }

    /// 设置指定 `TabsDesc` 控件键当前激活的标签索引。
    pub fn set_tab_active(&self, key: u64, active: usize) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::TabsState>(key);
        st.active = active;
    }

    /// 取出并消费指定标签栏最近一次关闭请求（含左键点击 `×` 与鼠标中键点击标签页）。
    pub fn take_tab_close_request(&self, key: u64) -> Option<TabHitTarget> {
        self.tab_close_requests.borrow_mut().remove(&key)
    }

    /// 取出并消费指定标签栏最近一次 `+` 新建按钮点击请求。
    pub fn take_tab_add_request(&self, key: u64) -> bool {
        self.tab_add_requests.borrow_mut().remove(&key)
    }

    /// 取出并消费指定标签栏最近一次 `+ | v` 右侧下拉菜单按钮点击请求，返回其逻辑锚点矩形。
    pub fn take_tab_add_dropdown_request(&self, key: u64) -> Option<Rect> {
        self.tab_add_dropdown_requests.borrow_mut().remove(&key)
    }

    /// 取出并消费指定标签栏最左端常驻「全部标签列表」下拉按钮点击请求，返回其逻辑锚点矩形。
    pub fn take_tab_list_dropdown_request(&self, key: u64) -> Option<Rect> {
        self.tab_list_dropdown_requests.borrow_mut().remove(&key)
    }

    /// 取出并消费指定标签栏最近一次自定义 `TabStripAction::IconButton` 点击请求，返回 `(action_id, anchor)`。
    pub fn take_tab_action_request(&self, key: u64) -> Option<(u64, Rect)> {
        self.tab_action_requests.borrow_mut().remove(&key)
    }

    /// 查询指定标签栏最近一次右键上下文菜单命中的具体标签目标（索引与 ID）。
    #[must_use]
    pub fn tab_context_target(&self, key: u64) -> Option<TabHitTarget> {
        self.tab_context_targets.borrow().get(&key).copied()
    }

    /// 取出并消费指定标签栏最近一次右键命中的标签目标。
    pub fn take_tab_context_target(&self, key: u64) -> Option<TabHitTarget> {
        self.tab_context_targets.borrow_mut().remove(&key)
    }

    pub(crate) fn record_tab_close_request(&self, key: u64, target: TabHitTarget) {
        self.tab_close_requests.borrow_mut().insert(key, target);
    }

    pub(crate) fn record_tab_add_request(&self, key: u64) {
        self.tab_add_requests.borrow_mut().insert(key);
    }

    pub(crate) fn record_tab_add_dropdown_request(&self, key: u64, anchor: Rect) {
        self.tab_add_dropdown_requests
            .borrow_mut()
            .insert(key, anchor);
    }

    pub(crate) fn record_tab_list_dropdown_request(&self, key: u64, anchor: Rect) {
        self.tab_list_dropdown_requests
            .borrow_mut()
            .insert(key, anchor);
    }

    pub(crate) fn record_tab_action_request(&self, key: u64, action_id: u64, anchor: Rect) {
        self.tab_action_requests
            .borrow_mut()
            .insert(key, (action_id, anchor));
    }

    pub(crate) fn record_tab_context_target(&self, key: u64, target: TabHitTarget) {
        self.tab_context_targets.borrow_mut().insert(key, target);
    }

    /// 取出并消费指定上下文菜单（按传给 `ViewBuilder::context_menu` 的 `key` 索引）
    /// 最近一次被用户左键点击激活的菜单项索引。
    pub fn take_context_menu_activated(&self, key: u64) -> Option<usize> {
        self.context_menu_activated
            .borrow_mut()
            .remove(&key)
            .and_then(|path| path.last().copied())
    }

    /// 取出并消费指定上下文菜单最近一次左键点击激活的完整索引路径（支持级联子菜单）。
    #[must_use]
    pub fn take_context_menu_activated_path(&self, key: u64) -> Option<Vec<usize>> {
        self.context_menu_activated.borrow_mut().remove(&key)
    }

    pub(crate) fn record_context_menu_activated_path(&self, key: u64, path: Vec<usize>) {
        self.context_menu_activated.borrow_mut().insert(key, path);
    }

    /// 读取指定 `HotkeyInputDesc` 控件键已录制的快捷键字符串。
    #[must_use]
    pub fn hotkey_input_text(&self, key: u64) -> Option<String> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::hotkey_input::HotkeyInputState>(key)
            .and_then(unbound_widgets::hotkey_input::HotkeyInputState::formatted_chord)
    }

    /// 重置或清空指定 `HotkeyInputDesc` 控件键的录制状态。
    pub fn clear_hotkey_input(&self, key: u64, start_recording: bool) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::hotkey_input::HotkeyInputState>(key);
        st.clear();
        st.recording = start_recording;
    }

    /// 读取指定 `AutoCompleteDesc` 控件键当前的查询文本。
    #[must_use]
    pub fn autocomplete_value(&self, key: u64) -> Option<String> {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::autocomplete::AutoCompleteState>(key)
            .map(|st| st.query.clone())
    }

    /// 设置指定 `AutoCompleteDesc` 控件键的查询文本。
    pub fn set_autocomplete_value(&self, key: u64, value: impl Into<String>) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::autocomplete::AutoCompleteState>(key);
        st.query = value.into();
    }

    /// 在本次归约后调度一个经 `after` 触发的单次事件。
    ///
    /// 先分配 token 并传给 `make`，使事件能携带自身将被派发时的 token；
    /// 事件归约完成后，运行时将其正式入队。
    ///
    pub fn set_timeout(
        &mut self,
        after: Duration,
        make: impl FnOnce(TimerToken) -> AppEvent,
    ) -> TimerToken {
        let token = self.allocate_timer();
        self.timer_requests.push(TimerRequest {
            token,
            delay_ms: millis(after),
            period_ms: None,
            event: make(token),
        });
        token
    }

    /// 调度每隔 `period` 触发一次的重复事件。
    pub fn set_interval(
        &mut self,
        period: Duration,
        make: impl FnOnce(TimerToken) -> AppEvent,
    ) -> TimerToken {
        let token = self.allocate_timer();
        self.timer_requests.push(TimerRequest {
            token,
            delay_ms: millis(period),
            period_ms: Some(millis(period)),
            event: make(token),
        });
        token
    }

    /// 取消先前调度的定时器。
    pub fn cancel_timer(&mut self, token: TimerToken) {
        self.timer_cancels.push(token);
    }

    /// 冒泡派发过程中当前正在处理的节点键（例如在 `AppEvent::Key` 冒泡时区分命中祖先）。
    #[must_use]
    pub const fn event_target(&self) -> Option<u64> {
        self.event_target
    }

    /// 当前正在处理的键盘事件是否为操作系统自动重复（长按连发）。
    #[must_use]
    pub const fn is_key_repeat(&self) -> bool {
        self.key_repeat
    }

    /// 在工作线程上运行 `task` 并归约其返回的事件。
    ///
    /// 结果将在下一次 [`AppRuntime::poll_async`]（每帧开头自动调用）中投递；
    /// 在此期间 [`AppWaker`] 会唤醒休眠的事件循环。
    ///
    /// 获取可跨线程克隆的事件发送器（供外部 Tokio 任务或 `LauncherEventHub` 桥接使用）。
    #[must_use]
    pub fn event_sender(&self) -> Option<AppEventSender> {
        self.async_sender.as_ref().map(|sender| AppEventSender {
            sender: sender.clone(),
            waker: self.waker.clone(),
        })
    }

    /// 返回当前统一治理的全局 [`unbound_theme::LoadingFeedbackPolicy`]。
    #[must_use]
    pub const fn loading_feedback_policy(&self) -> unbound_theme::LoadingFeedbackPolicy {
        self.loading_feedback_policy
    }

    /// 解析 [`unbound_theme::LoadingFeedbackSettings`] 并注入 [`Self::loading_feedback_policy`]（单一注入闭环）。
    pub fn apply_loading_feedback_settings(
        &mut self,
        settings: &unbound_theme::LoadingFeedbackSettings,
    ) {
        self.loading_feedback_policy = settings.resolve_policy();
    }

    /// 覆写全局 [`unbound_theme::LoadingFeedbackPolicy`]（自动钳制至 `0..=2000ms`）。
    pub fn set_loading_feedback_policy(&mut self, policy: unbound_theme::LoadingFeedbackPolicy) {
        self.loading_feedback_policy = policy.normalized();
    }

    /// 返回最近一帧汇总的只读性能快照（ADR-0071）。
    #[must_use]
    pub fn performance_snapshot(&self) -> &PerformanceSnapshot {
        &self.performance_snapshot
    }

    /// 返回窗口级托管性能监测器当前是否可见。
    #[must_use]
    pub const fn performance_monitor_visible(&self) -> bool {
        self.perf_monitor_visible
    }

    /// 显式设置窗口级托管性能监测器显隐状态。
    pub fn set_performance_monitor_visible(&mut self, visible: bool) {
        self.perf_monitor_visible = visible;
        self.pending_perf_visible = Some(visible);
    }

    /// 切换窗口级托管性能监测器显隐状态并返回新值。
    pub fn toggle_performance_monitor(&mut self) -> bool {
        let next = !self.perf_monitor_visible;
        self.set_performance_monitor_visible(next);
        next
    }

    /// 设置窗口级托管性能监测器的停靠角。
    pub fn set_performance_monitor_corner(&mut self, corner: PerformanceMonitorCorner) {
        self.pending_perf_corner = Some(corner);
    }

    /// 设置窗口级托管性能监测器是否启用鼠标穿透。
    pub fn set_performance_monitor_click_through(&mut self, click_through: bool) {
        self.pending_perf_click_through = Some(click_through);
    }

    /// 覆写或禁用窗口级托管性能监测器热键（传 `None` 禁用默认 `F9` 绑定）。
    pub fn set_performance_monitor_hotkey(&mut self, hotkey: Option<AppKey>) {
        self.pending_perf_hotkey = Some(hotkey);
    }

    /// 设置窗口级 UI DevTools 启用策略（`Enabled` / `HotkeyOnly` / `Disabled`）。
    pub fn set_devtools_policy(&mut self, policy: unbound_devtools::DevToolsPolicy) {
        self.devtools_policy = policy;
        self.pending_devtools_policy = Some(policy);
    }

    /// 设置窗口级宿主右键菜单截图策略（`FollowDevTools` / `Always` / `Disabled`）。
    pub fn set_context_menu_screenshot_policy(&mut self, policy: ContextMenuScreenshotPolicy) {
        self.context_menu_screenshot_policy = policy;
        self.pending_context_menu_screenshot_policy = Some(policy);
    }

    /// 请求切换 UI DevTools 面板开关（若当前策略为 `Disabled` 则被忽略）。
    pub fn request_devtools_toggle(&mut self) {
        self.pending_devtools_toggle = true;
    }

    /// 请求切换 UI DevTools Pick Element 拾取模式（若当前策略为 `Disabled` 则被忽略）。
    pub fn request_devtools_pick(&mut self) {
        self.pending_devtools_pick = true;
    }

    /// 请求立即开启 UI DevTools 并锁定 `pos` 坐标下的页面元素。
    pub fn request_devtools_inspect_at(&mut self, pos: Vec2) {
        self.pending_devtools_inspect_at = Some(pos);
    }

    /// 导出当前 UI DevTools 的可持久化布局与诊断叠层快照。
    #[must_use]
    pub fn devtools_layout_snapshot(&self) -> unbound_devtools::DevToolsLayoutSnapshot {
        self.devtools_layout_snapshot.clone()
    }

    /// 应用持久化 UI DevTools 布局与诊断叠层快照（在下一帧同步到运行时状态机）。
    pub fn apply_devtools_layout_snapshot(
        &mut self,
        snapshot: &unbound_devtools::DevToolsLayoutSnapshot,
    ) {
        self.devtools_layout_snapshot = snapshot.clone();
        self.pending_devtools_layout_snapshot = Some(snapshot.clone());
    }

    /// 注册或更新一条下游业务自定义性能指标。
    pub fn set_custom_perf_metric(
        &mut self,
        label: impl Into<String>,
        value: impl Into<String>,
        detail: Option<String>,
    ) {
        self.pending_custom_metrics
            .push((label.into(), value.into(), detail));
    }

    /// 清空全部下游业务自定义性能指标。
    pub fn clear_custom_perf_metrics(&mut self) {
        self.pending_custom_metrics.clear();
        self.pending_clear_custom_metrics = true;
    }

    /// 当前生效的物理/逻辑总缩放比例（`os_scale * ui_scale`，统一钳制在 `[0.5, 4.0]`，ADR-0137）。
    ///
    /// 布局在逻辑单位（`(physical_viewport / effective_scale).max(1.0)`）下求解，
    /// 字形光栅化与 GPU 相机再按 `effective_scale` 映射回物理像素。
    #[must_use]
    pub fn effective_scale(&self) -> f32 {
        let os = if self.os_scale.is_finite() && self.os_scale > 0.0 {
            self.os_scale
        } else {
            1.0
        };
        let ui = if self.ui_scale.is_finite() && self.ui_scale > 0.0 {
            self.ui_scale
        } else {
            1.0
        };
        (os * ui).clamp(0.5, 4.0)
    }

    /// 当前渲染表面的物理像素尺寸基准。
    #[must_use]
    pub const fn physical_viewport(&self) -> Vec2 {
        self.physical_viewport
    }

    /// 根据当前物理像素视口与有效缩放比（`os_scale * ui_scale`）立即重算逻辑视口 `self.viewport`。
    pub fn sync_viewport_from_physical(&mut self) -> Vec2 {
        let scale = self.effective_scale();
        if self.physical_viewport.x > 0.0 && self.physical_viewport.y > 0.0 {
            self.viewport = Vec2::new(
                (self.physical_viewport.x / scale).max(1.0),
                (self.physical_viewport.y / scale).max(1.0),
            );
        }
        self.viewport
    }

    /// 更新操作系统物理显示 DPI 缩放比（`os_scale`）并同步重算逻辑视口。
    pub fn set_os_scale(&mut self, os_scale: f32) -> f32 {
        let valid = if os_scale.is_finite() && os_scale > 0.0 {
            os_scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        self.os_scale = valid;
        self.sync_viewport_from_physical();
        valid
    }

    /// 设置全局透明效果开关（关闭时应用内亚克力浮层自动回退纯色底板）。
    pub fn set_transparency_enabled(&mut self, enabled: bool) {
        self.transparency_enabled = enabled;
    }

    /// 读取全局透明效果开关。
    #[must_use]
    pub const fn transparency_enabled(&self) -> bool {
        self.transparency_enabled
    }

    /// 设置全局表面材质风格（ADR-0085）。
    pub fn set_surface_style(&mut self, style: unbound_theme::SurfaceStyle) {
        self.surface_style = style;
    }

    /// 读取当前保存的全局表面材质风格（系统透明策略关闭或高对比度降级时仍保留用户偏好）。
    #[must_use]
    pub const fn surface_style(&self) -> unbound_theme::SurfaceStyle {
        self.surface_style
    }

    /// 设置全局圆角系统偏好；当设置发生变化时自动映射 [`unbound_theme::WindowCornerTier`] 并入队原生窗口圆角偏好。
    pub fn set_corner_settings(&mut self, settings: unbound_theme::CornerSettings) {
        if self.corner_settings != settings {
            self.corner_settings = settings;
            let pref = match settings.window_corner_tier() {
                unbound_theme::WindowCornerTier::DoNotRound => {
                    unbound_platform::WindowCornerPreference::DoNotRound
                }
                unbound_theme::WindowCornerTier::RoundSmall => {
                    unbound_platform::WindowCornerPreference::RoundSmall
                }
                unbound_theme::WindowCornerTier::Round => {
                    unbound_platform::WindowCornerPreference::Round
                }
            };
            self.pending_corner_preference = Some(pref);
        }
    }

    /// 读取当前全局圆角系统偏好设置。
    #[must_use]
    pub const fn corner_settings(&self) -> unbound_theme::CornerSettings {
        self.corner_settings
    }

    /// 构造当前帧的全局圆角解析上下文。
    #[must_use]
    pub const fn corner_context(&self) -> unbound_theme::CornerContext {
        unbound_theme::CornerContext::new(self.corner_settings)
    }

    /// 设置全局外框与焦点几何度量配置（自动钳制主宽度至 `1.0..=4.0px` 与间距至 `0.0..=4.0px`）。
    pub fn set_outline_settings(&mut self, settings: unbound_theme::OutlineSettings) {
        self.outline_settings = settings.sanitized();
    }

    /// 读取当前全局外框与焦点几何度量配置。
    #[must_use]
    pub const fn outline_settings(&self) -> unbound_theme::OutlineSettings {
        self.outline_settings
    }

    /// 设置全局工作区标签页宽度策略（自动清洗至合法范围）。
    pub fn set_tab_sizing(&mut self, settings: unbound_theme::TabSizingSettings) {
        self.tab_sizing = settings.sanitized();
    }

    /// 读取当前全局工作区标签页宽度策略。
    #[must_use]
    pub const fn tab_sizing(&self) -> unbound_theme::TabSizingSettings {
        self.tab_sizing
    }

    /// 读取当前全局外框与焦点的标准化只读度量（选中外框 `1.0x`、轻焦点 `0.75x`、外扩间距与焦点环缩放）。
    #[must_use]
    pub fn outline_metrics(&self) -> unbound_theme::OutlineMetrics {
        self.outline_settings.metrics()
    }

    /// 设置框架级左键单击误触冷却时长（毫秒，`0` 表示关闭），并入队热同步至 [`Router`] / [`PointerState`]。
    pub fn set_single_click_cooldown_ms(&mut self, cooldown_ms: u32) {
        self.single_click_cooldown_ms = cooldown_ms;
        self.pending_single_click_cooldown_ms = Some(cooldown_ms);
    }

    /// 读取当前框架级左键单击误触冷却时长（毫秒，`0` 表示关闭）。
    #[must_use]
    pub const fn single_click_cooldown_ms(&self) -> u32 {
        self.single_click_cooldown_ms
    }

    /// 取出待同步至 [`Router`] 的左键单击误触冷却变更。
    pub fn take_pending_single_click_cooldown_ms(&mut self) -> Option<u32> {
        self.pending_single_click_cooldown_ms.take()
    }

    /// 设置框架级防误触拖拽守卫配置（自动强制执行安全下限钳制），并入队热同步至 [`AppRuntime`]。
    pub fn set_drag_guard_config(&mut self, config: unbound_workspace::DragGuardConfig) {
        let sanitized = config.sanitized();
        self.drag_guard_config = sanitized;
        self.pending_drag_guard_config = Some(sanitized);
    }

    /// 读取当前框架级防误触拖拽守卫配置。
    #[must_use]
    pub const fn drag_guard_config(&self) -> unbound_workspace::DragGuardConfig {
        self.drag_guard_config
    }

    /// 取出待同步至 [`AppRuntime`] 的防误触拖拽守卫配置变更。
    pub fn take_pending_drag_guard_config(&mut self) -> Option<unbound_workspace::DragGuardConfig> {
        self.pending_drag_guard_config.take()
    }

    /// 显式入队原生窗口圆角偏好（由窗口运行器同步至 `NativeWindow::set_corner_preference`）。
    pub fn set_corner_preference(&mut self, preference: unbound_platform::WindowCornerPreference) {
        self.pending_corner_preference = Some(preference);
    }

    /// 取出待同步至原生窗口的圆角偏好变更。
    pub fn take_pending_corner_preference(
        &mut self,
    ) -> Option<unbound_platform::WindowCornerPreference> {
        self.pending_corner_preference.take()
    }

    /// 构造当前帧的表面材质解析上下文（ADR-0085，主 `SceneCollector` 管线显式启用 `supports_backdrop = true`）。
    #[must_use]
    pub const fn surface_context(&self) -> unbound_widgets::SurfaceContext {
        unbound_widgets::SurfaceContext {
            theme: self.theme,
            style: self.surface_style,
            system_transparency_enabled: self.transparency_enabled,
            corner: self.corner_context(),
            supports_backdrop: true,
        }
    }

    /// 静默设置全局 UI 缩放比例（钳制在 `MIN_APP_ZOOM..=MAX_APP_ZOOM` 并同步逻辑视口），
    /// 不唤醒界面缩放浮层（适用于冷启动恢复持久化缩放比）。
    pub fn set_ui_scale_silent(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        self.ui_scale = clamped;
        self.scale_osd.sync_scale_silent(clamped);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        self.sync_viewport_from_physical();
        clamped
    }

    /// 设置全局 UI 缩放比例（钳制在 `MIN_APP_ZOOM..=MAX_APP_ZOOM` 并同步逻辑视口）；
    /// 仅在缩放比例实际变更时唤醒界面缩放浮层，传入相同值不无故闪现。
    pub fn set_ui_scale(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(
                unbound_theme::zoom::MIN_APP_ZOOM,
                unbound_theme::zoom::MAX_APP_ZOOM,
            )
        } else {
            1.0
        };
        let changed = (clamped - self.ui_scale).abs() > 1e-4;
        self.ui_scale = clamped;
        if changed {
            self.scale_osd.trigger_show(clamped, self.motion_policy);
        } else {
            self.scale_osd.sync_scale_silent(clamped);
        }
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        self.sync_viewport_from_physical();
        clamped
    }

    /// 返回当前设置的全局界面字体族覆盖（`None` 表示使用平台默认界面字体）。
    #[must_use]
    pub fn ui_font_family(&self) -> Option<&str> {
        self.ui_font_family.as_deref()
    }

    /// 设置全局界面字体族覆盖（空白字符串视为恢复平台默认）。
    pub fn set_ui_font_family(&mut self, family: Option<String>) {
        self.ui_font_family = family.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
    }

    /// 返回当前设置的全局东亚/中文字体族覆盖（`None` 表示跟随语言默认 CJK 字体）。
    #[must_use]
    pub fn cjk_font_family(&self) -> Option<&str> {
        self.cjk_font_family.as_deref()
    }

    /// 设置全局东亚/中文字体族覆盖（空白字符串视为恢复语言默认）。
    pub fn set_cjk_font_family(&mut self, family: Option<String>) {
        self.cjk_font_family = family.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
    }

    /// 返回当前生效的东亚字体族（用户显式覆盖优先，否则回退至界面语言绑定的 `cjk_family`）。
    #[must_use]
    pub fn effective_cjk_family(&self) -> Option<&str> {
        self.cjk_font_family.as_deref().or(self.cjk_family)
    }

    /// 返回当前设置的全局等宽字体族覆盖（`None` 表示使用平台默认等宽字体）。
    #[must_use]
    pub fn mono_font_family(&self) -> Option<&str> {
        self.mono_font_family.as_deref()
    }

    /// 设置全局等宽字体族覆盖（空白字符串视为恢复平台默认）。
    pub fn set_mono_font_family(&mut self, family: Option<String>) {
        self.mono_font_family = family.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        });
    }

    /// 返回当前生效的全局文字字号缩放因子（钳制在 `0.75..=2.0`）。
    #[must_use]
    pub fn font_scale(&self) -> f32 {
        if self.font_scale.is_finite() {
            self.font_scale.clamp(0.75, 2.0)
        } else {
            1.0
        }
    }

    /// 设置全局文字字号缩放因子（钳制在 `0.75..=2.0`，非有限值回退 `1.0`）。
    pub fn set_font_scale(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(0.75, 2.0)
        } else {
            1.0
        };
        self.font_scale = clamped;
        clamped
    }

    /// 按档位步进全局 UI 缩放比例（`delta_steps = 1` 放大一档，`-1` 缩小一档，同步重算逻辑视口）。
    ///
    /// 无论是否已撞击 `100%` / `350%` 上下限边界，都会唤醒界面缩放浮层向用户提供即时反馈。
    pub fn step_ui_scale(&mut self, delta_steps: i32) -> f32 {
        let next = unbound_theme::presets::step_ui_scale(self.ui_scale, delta_steps);
        self.ui_scale = next;
        self.scale_osd.trigger_show(next, self.motion_policy);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        self.sync_viewport_from_physical();
        next
    }

    /// 运行期开启或关闭运行时托管的界面缩放浮层（禁用时立即隐藏）。
    pub fn set_scale_osd_enabled(&mut self, enabled: bool) {
        self.scale_osd.set_enabled(enabled);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
    }

    /// 返回运行时托管的界面缩放浮层当前是否启用。
    #[must_use]
    pub const fn scale_osd_enabled(&self) -> bool {
        self.scale_osd.config.enabled
    }

    /// 更新运行时托管的界面缩放浮层配置（锚点、倒计时、尺寸与 `Ctrl+滚轮` 开关等）。
    pub fn set_scale_osd_config(&mut self, config: ScaleOsdConfig) {
        self.scale_osd.set_config(config);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
    }

    /// 读取当前界面缩放浮层配置。
    #[must_use]
    pub const fn scale_osd_config(&self) -> ScaleOsdConfig {
        self.scale_osd.config
    }

    /// 立即关闭当前显示的界面缩放浮层。
    pub fn dismiss_scale_osd(&mut self) {
        self.scale_osd.hide_immediately();
        self.scale_osd_remaining = 0.0;
    }

    /// 返回界面缩放浮层当前是否在屏幕上可见（包含淡入、保持与淡出阶段）。
    #[must_use]
    pub fn is_scale_osd_visible(&self) -> bool {
        self.scale_osd.is_visible_on_screen()
    }

    /// 返回界面缩放浮层当前淡入/淡出不透明度（`0.0..=1.0`）。
    #[must_use]
    pub fn scale_osd_opacity(&self) -> f32 {
        if self.scale_osd.is_visible_on_screen() {
            self.scale_osd.opacity
        } else {
            0.0
        }
    }

    /// 只读借用底层 [`unbound_widgets::ScaleOsdState`] 状态机。
    #[must_use]
    pub const fn scale_osd_state(&self) -> &unbound_widgets::ScaleOsdState {
        &self.scale_osd.state
    }

    /// 构建当前帧的界面缩放浮层只读快照（未显示或已禁用时返回 `None`）。
    #[must_use]
    pub fn scale_osd_frame(&self) -> Option<ScaleOsdFrame> {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        self.scale_osd.build_frame(
            viewport,
            self.transparency_enabled,
            self.theme == ThemeKind::HighContrast,
        )
    }

    pub(crate) fn tick_scale_osd(&mut self, dt_secs: f32) -> bool {
        let changed = self.scale_osd.tick(dt_secs, self.motion_policy);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        changed
    }

    pub(crate) fn take_scale_osd_dirty(&mut self) -> bool {
        self.scale_osd.take_dirty()
    }

    pub(crate) fn begin_scale_osd_fade_out(&mut self) {
        self.scale_osd.begin_fade_out(self.motion_policy);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
    }

    pub(crate) fn hit_test_scale_osd(&self, pos: Vec2) -> (bool, Option<ScaleOsdButton>) {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        self.scale_osd.hit_test(viewport, pos)
    }

    pub(crate) fn set_scale_osd_pressed(&mut self, btn: Option<ScaleOsdButton>) -> bool {
        let changed = self.scale_osd.pressed_button != btn;
        self.scale_osd.pressed_button = btn;
        changed
    }

    pub(crate) const fn scale_osd_pressed(&self) -> Option<ScaleOsdButton> {
        self.scale_osd.pressed_button
    }

    pub(crate) fn build_scale_osd_desc(&self) -> unbound_widgets::ScaleOsdDesc {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        self.scale_osd.build_desc(
            viewport,
            self.transparency_enabled,
            self.theme == ThemeKind::HighContrast,
        )
    }

    pub fn spawn(&self, task: impl FnOnce() -> AppEvent + Send + 'static) {
        let Some(sender) = self.async_sender.clone() else {
            return;
        };
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let event = task();
            if sender.send(event).is_ok() {
                waker.wake();
            }
        });
    }

    pub(crate) fn allocate_timer(&self) -> TimerToken {
        let id = self.timer_tokens.get().saturating_add(1);
        self.timer_tokens.set(id);
        TimerToken::new(id)
    }

    /// 为运行时排空定时器请求。
    pub(crate) fn take_timer_requests(&mut self) -> (Vec<TimerRequest>, Vec<TimerToken>) {
        (
            core::mem::take(&mut self.timer_requests),
            core::mem::take(&mut self.timer_cancels),
        )
    }

    /// 共享运行时的定时器 token 计数器。
    pub(crate) fn share_timer_tokens(&mut self, tokens: Rc<Cell<u64>>) {
        self.timer_tokens = tokens;
    }

    /// 与视图共享运行时的局部状态池。
    pub(crate) fn share_state(&mut self, state: Rc<RefCell<WidgetStateStore>>) {
        self.widget_state = state;
    }

    /// 安装 [`Self::spawn`] 与 [`Self::event_sender`] 使用的通道与共享唤醒器槽位。
    pub(crate) fn install_async(&mut self, sender: Sender<AppEvent>, waker: SharedAppWaker) {
        self.async_sender = Some(sender);
        self.waker = waker;
    }

    /// 查询绑定在指定控件键上的强类型 Action。
    #[must_use]
    pub fn action<A: Clone + Send + Sync + 'static>(&self, key: u64) -> Option<A> {
        self.widget_state.borrow().get::<A>(key).cloned()
    }

    /// 从已解析的交互事件中直接提取绑定的强类型 Action（若事件具有目标节点且匹配类型）。
    #[must_use]
    pub fn action_from_event<A: Clone + Send + Sync + 'static>(
        &self,
        event: &AppEvent,
    ) -> Option<A> {
        event.action::<A>(self)
    }

    /// 提取并移除绑定在指定控件键上的强类型 Action（单次消费模式）。
    pub fn take_action<A: Send + Sync + 'static>(&self, key: u64) -> Option<A> {
        self.widget_state.borrow_mut().remove_state::<A>(key)
    }

    /// 排入一条待窗口运行器执行的窗口控制命令。
    pub fn push_window_command(&mut self, command: WindowCommand) {
        self.pending_window_commands.push(command);
    }

    /// 请求平台启动原生 OLE 向外文件拖出操作。
    pub fn request_external_file_drag(
        &mut self,
        request: unbound_platform::OutboundFileDragRequest,
    ) {
        self.pending_window_commands
            .push(WindowCommand::BeginExternalFileDrag(request));
    }

    /// 请求平台启动支持多形态载荷与 30ms 外部目标反馈回调的原生外拖操作。
    pub fn request_external_drag(&mut self, request: unbound_platform::OutboundDragRequest) {
        self.pending_window_commands
            .push(WindowCommand::BeginExternalDrag(request));
    }

    /// 动态更新窗口运行器的自适应帧节流策略。
    pub fn set_throttle_policy(&mut self, policy: unbound_platform::RenderThrottlePolicy) {
        self.pending_window_commands
            .push(WindowCommand::SetThrottlePolicy(policy));
    }

    /// 请求多窗口协调器打开一个辅助窗口。
    pub fn open_window(&mut self, config: unbound_platform::WindowConfig) {
        self.pending_window_commands
            .push(WindowCommand::OpenWindow(config));
    }

    /// 请求多窗口协调器关闭指定标识的窗口。
    pub fn close_window(&mut self, id: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::CloseWindow(id));
    }

    /// 请求应用框架无条件关闭全部窗口并有序退出整个进程（跳过所有窗口的 [`WindowClosePolicy`] 与 `HideToTray`）。
    pub fn exit_app(&mut self) {
        self.pending_window_commands.push(WindowCommand::ExitApp);
    }

    /// 注册自定义 RGBA8 位图光标并返回句柄；输入尺寸或缓冲无效时返回占位句柄 `CustomCursorId(0)`（呈现时安全降级为默认光标）。
    #[must_use]
    pub fn register_custom_cursor(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
    ) -> CustomCursorId {
        self.try_register_custom_cursor(rgba, width, height, hotspot_x, hotspot_y)
            .unwrap_or(CustomCursorId(0))
    }

    /// 尝试注册自定义 RGBA8 位图光标；若宽高为 0、超过上限或缓冲长度不匹配则返回 `None`。
    #[must_use]
    pub fn try_register_custom_cursor(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        hotspot_x: u32,
        hotspot_y: u32,
    ) -> Option<CustomCursorId> {
        unbound_platform::register_custom_cursor(rgba, width, height, hotspot_x, hotspot_y)
    }

    /// 注销已注册的自定义位图光标并释放其关联的平台句柄。
    pub fn unregister_custom_cursor(&mut self, id: CustomCursorId) -> bool {
        unbound_platform::unregister_custom_cursor(id)
    }

    /// 上报输入法（IME）候选框锚点区域（物理像素坐标）。
    pub fn set_ime_cursor_area(&mut self, x: i32, y: i32, width: u32, height: u32) {
        self.pending_window_commands
            .push(WindowCommand::SetImeCursorArea {
                x,
                y,
                width,
                height,
            });
    }

    /// 设置当前原生窗口可见性。
    pub fn set_window_visible(&mut self, visible: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetVisible(visible));
    }

    /// 请求先完成一帧无模态层干净画面 `present` 刷新交换链，再隐藏当前原生窗口。
    ///
    /// 用于关闭模态确认弹窗后立即隐藏窗口到托盘的场景，消除下次唤醒窗口时闪现旧弹窗残影。
    pub fn hide_window_after_present(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::HideAfterCleanPresent);
    }

    /// 请求先完成一帧干净画面 `present` 刷新交换链，再最小化当前原生窗口。
    pub fn minimize_window_after_present(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::MinimizeAfterCleanPresent);
    }

    /// 更新当前窗口的自动内容护盾触发策略。
    pub fn set_content_shield_policy(
        &mut self,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetContentShieldPolicy(policy));
    }

    /// 切换当前窗口的内容护盾激活态，并可选同步 Iconic 占位缩略图外观规格。
    pub fn set_content_shield_active(
        &mut self,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetContentShieldActive {
                active,
                iconic_placeholder,
            });
    }

    /// 更新当前窗口内容护盾使用的 Iconic 占位缩略图外观规格。
    pub fn set_content_shield_iconic_spec(
        &mut self,
        spec: unbound_platform::IconicPlaceholderSpec,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetContentShieldIconicSpec(spec));
    }

    /// 恢复隐藏或最小化的窗口并激活到前台。
    pub fn activate_window_foreground(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::ActivateForeground);
    }

    /// Sets the current native window outer top-left position in physical screen pixels.
    pub fn set_window_outer_position(&mut self, x: i32, y: i32) {
        self.pending_window_commands
            .push(WindowCommand::SetOuterPosition { x, y });
    }

    /// 同步设置当前原生窗口外框位置与客户区尺寸（物理像素）。
    pub fn set_window_bounds(&mut self, x: i32, y: i32, width: u32, height: u32) {
        self.pending_window_commands
            .push(WindowCommand::SetOuterPosition { x, y });
        self.pending_window_commands
            .push(WindowCommand::SetInnerSize { width, height });
    }

    /// 原子设置当前标准窗口外框在屏幕坐标系中的物理矩形（单次系统调用，避免位置与尺寸分步闪烁）。
    pub fn set_window_outer_rect_current(&mut self, rect: unbound_platform::ScreenRect) {
        self.pending_window_commands
            .push(WindowCommand::SetOuterRect(rect));
    }

    /// 运行时动态更新当前窗口最小逻辑尺寸（传入 `None` 表示取消最小尺寸限制）。
    pub fn set_window_min_size(&mut self, min_size: Option<(u32, u32)>) {
        self.pending_window_commands
            .push(WindowCommand::SetMinSize(min_size));
    }

    /// 运行时动态更新当前窗口最大逻辑尺寸（传入 `None` 表示取消最大尺寸限制）。
    pub fn set_window_max_size(&mut self, max_size: Option<(u32, u32)>) {
        self.pending_window_commands
            .push(WindowCommand::SetMaxSize(max_size));
    }

    /// 设置当前原生窗口的最大化状态。
    pub fn set_window_maximized(&mut self, maximized: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetMaximized {
                maximized,
                normal_bounds: None,
            });
    }

    /// 设置当前原生窗口最大化或还原状态，并可选附带正常态物理外框。
    ///
    /// 当 `maximized == false` 且 `normal_bounds` 为 `Some(rect)` 时，Win32 走
    /// `SetWindowPlacement` 单帧无闪烁直落目标外框。
    pub fn set_window_maximized_with_bounds(
        &mut self,
        maximized: bool,
        normal_bounds: Option<unbound_platform::ScreenRect>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetMaximized {
                maximized,
                normal_bounds,
            });
    }

    /// 当前窗口后端是否支持客户端显式指定全局屏幕坐标定位。
    ///
    /// - Win32 与 X11 返回 `true`；
    /// - Wayland 返回 `false`（上层应安全降级为仅尺寸调整）。
    #[must_use]
    pub const fn supports_global_window_positioning(&self) -> bool {
        self.supports_global_window_positioning
    }

    /// Requests toggling runtime always-on-top for the current window (standard or floating).
    pub fn set_always_on_top(&mut self, topmost: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetAlwaysOnTop(topmost));
    }

    /// 设置当前原生窗口的物理像素裁剪区域；传入 `None` 时清除裁剪并恢复完整窗口外形。
    pub fn set_window_region(&mut self, region: Option<WindowRegion>) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowRegion(region));
    }

    /// 请求切换当前窗口的后景材质意图；传入 `Some(WindowBackdropMaterial::Transparent)` 可开启纯透明无材质窗口。
    pub fn set_backdrop(&mut self, backdrop: Option<WindowBackdropMaterial>) {
        self.window_backdrop = backdrop;
        self.pending_backdrop = Some(backdrop);
    }

    /// 返回当前窗口生效或最近请求的后景材质意图。
    #[must_use]
    pub const fn backdrop(&self) -> Option<WindowBackdropMaterial> {
        self.window_backdrop
    }

    /// 请求调整当前窗口的后景效果强度（`0.0..=1.0`，默认 `1.0`；非有限值自动回退 `1.0` 并钳制）。
    pub fn set_backdrop_strength(&mut self, strength: f32) {
        let sanitized = unbound_backdrop::sanitize_backdrop_strength(strength);
        self.backdrop_strength = sanitized;
        self.pending_backdrop_strength = Some(sanitized);
    }

    /// 返回当前窗口生效或最近请求的后景效果强度。
    #[must_use]
    pub const fn backdrop_strength(&self) -> f32 {
        self.backdrop_strength
    }

    /// Returns whether the current window is pinned above other windows.
    #[must_use]
    pub const fn is_always_on_top(&self) -> bool {
        self.window_always_on_top
    }

    /// 返回当前窗口是否处于系统级真全屏状态。
    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.window_fullscreen
    }

    /// 请求切换当前窗口的系统级真全屏状态。
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetFullscreen(fullscreen));
    }

    /// 请求切换指定窗口的系统级真全屏状态（多窗口协调器定向下发）。
    pub fn set_window_fullscreen(&mut self, id: unbound_platform::WindowId, fullscreen: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowFullscreen { id, fullscreen });
    }

    /// 更新当前窗口的任务栏进度条状态与进度值。
    pub fn set_taskbar_progress(
        &mut self,
        completed: u64,
        total: u64,
        state: unbound_platform::TaskbarProgressState,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTaskbarProgress {
                completed,
                total,
                state,
            });
    }

    pub(crate) fn share_tray_host(&mut self, host: Rc<RefCell<ManagedTrayHost>>) {
        self.tray_host = host;
    }

    /// 按配置挂载一个新的托管系统托盘实例并返回其唯一 [`unbound_platform::TrayId`]。
    pub fn mount_tray(
        &mut self,
        config: unbound_platform::TrayConfig,
    ) -> Result<unbound_platform::TrayId, String> {
        self.tray_host.borrow_mut().mount(config)
    }

    /// 卸载并销毁指定托管系统托盘实例。
    pub fn unmount_tray(&mut self, id: unbound_platform::TrayId) -> bool {
        self.tray_host.borrow_mut().unmount(id)
    }

    /// 更新指定托盘实例的悬停提示文案。
    pub fn tray_set_tooltip(
        &self,
        id: unbound_platform::TrayId,
        tooltip: impl Into<String>,
    ) -> bool {
        self.tray_host.borrow().set_tooltip(id, tooltip)
    }

    /// 更新指定托盘实例的图标来源。
    pub fn tray_set_icon(
        &self,
        id: unbound_platform::TrayId,
        icon: unbound_platform::TrayIconSource,
    ) -> bool {
        self.tray_host.borrow().set_icon(id, icon)
    }

    /// 更新指定托盘实例的运行状态。
    pub fn tray_set_status(
        &self,
        id: unbound_platform::TrayId,
        status: unbound_platform::TrayStatus,
    ) -> bool {
        self.tray_host.borrow().set_status(id, status)
    }

    /// 更新指定托盘实例的可见性。
    pub fn tray_set_visible(&self, id: unbound_platform::TrayId, visible: bool) -> bool {
        self.tray_host.borrow().set_visible(id, visible)
    }

    /// 整树提交声明式托盘常规菜单模型。
    pub fn tray_set_menu(
        &self,
        id: unbound_platform::TrayId,
        menu: unbound_platform::TrayMenuModel,
    ) -> Option<unbound_platform::TrayMenuDiff> {
        self.tray_host.borrow().set_menu(id, menu)
    }

    /// 整树提交声明式托盘心跳急救菜单模型。
    pub fn tray_set_rescue_menu(
        &self,
        id: unbound_platform::TrayId,
        menu: unbound_platform::TrayMenuModel,
    ) -> Option<unbound_platform::TrayMenuDiff> {
        self.tray_host.borrow().set_rescue_menu(id, menu)
    }

    /// 更新指定托盘实例的左键点击触发策略。
    pub fn tray_set_activation_policy(
        &self,
        id: unbound_platform::TrayId,
        policy: unbound_platform::TrayActivationPolicy,
    ) -> bool {
        self.tray_host.borrow().set_activation_policy(id, policy)
    }

    /// 更新指定托盘实例的外观主题模式。
    pub fn tray_set_theme(
        &self,
        id: unbound_platform::TrayId,
        theme: unbound_platform::TrayThemeMode,
    ) -> bool {
        self.tray_host.borrow().set_theme(id, theme)
    }

    /// 为指定托盘实例的菜单命令注册无需经过 GUI 主线程的同步急救回调。
    pub fn tray_register_rescue_callback(
        &self,
        id: unbound_platform::TrayId,
        menu_id: unbound_platform::TrayMenuId,
        callback: impl Fn() + Send + Sync + 'static,
    ) -> bool {
        self.tray_host
            .borrow()
            .register_rescue_callback(id, menu_id, callback)
    }

    /// 注销指定托盘实例的同步急救回调。
    pub fn tray_unregister_rescue_callback(
        &self,
        id: unbound_platform::TrayId,
        menu_id: unbound_platform::TrayMenuId,
    ) -> bool {
        self.tray_host
            .borrow()
            .unregister_rescue_callback(id, menu_id)
    }

    /// 经由指定托盘实例发出轻量桌面/气泡通知。
    pub fn tray_show_notification(
        &self,
        id: unbound_platform::TrayId,
        title: &str,
        body: &str,
        severity: unbound_platform::TrayNotificationSeverity,
    ) -> bool {
        self.tray_host
            .borrow()
            .show_notification(id, title, body, severity)
    }

    /// 更新指定托盘实例的心跳停滞判定阈值（毫秒）。
    pub fn tray_set_heartbeat_timeout_ms(
        &self,
        id: unbound_platform::TrayId,
        timeout_ms: u64,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_heartbeat_timeout_ms(id, timeout_ms)
    }

    /// 设置或清除指定托盘实例的心跳停滞判定覆写。
    pub fn tray_set_heartbeat_stalled_override(
        &self,
        id: unbound_platform::TrayId,
        stalled: Option<bool>,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_heartbeat_stalled_override(id, stalled)
    }

    /// 查询指定托盘实例当前是否处于心跳停滞状态。
    #[must_use]
    pub fn tray_is_heartbeat_stalled(&self, id: unbound_platform::TrayId) -> bool {
        self.tray_host.borrow().is_heartbeat_stalled(id)
    }

    /// 返回当前是否存在至少一个存活的托管系统托盘实例。
    #[must_use]
    pub fn has_live_tray(&self) -> bool {
        self.tray_host.borrow().has_live_tray()
    }

    /// 返回当前存活托管系统托盘实例数量。
    #[must_use]
    pub fn tray_active_count(&self) -> usize {
        self.tray_host.borrow().active_count()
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

    /// 更新指定托盘实例的自定义菜单认领超时时间（毫秒）。
    pub fn set_custom_menu_timeout_ms(
        &self,
        id: unbound_platform::TrayId,
        timeout_ms: u64,
    ) -> bool {
        self.tray_host
            .borrow()
            .set_custom_menu_timeout_ms(id, timeout_ms)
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

    /// 设置声明式窗口关闭策略（默认 [`WindowClosePolicy::ExitOnLastWindow`]）。
    pub fn set_window_close_policy(&mut self, policy: WindowClosePolicy) {
        self.window_close_policy = policy;
    }

    /// 返回当前生效的声明式窗口关闭策略。
    #[must_use]
    pub const fn window_close_policy(&self) -> WindowClosePolicy {
        self.window_close_policy
    }

    /// 返回当前实时键盘修饰键状态（`Shift` / `Ctrl` / `Alt` / `Meta`）。
    #[must_use]
    pub const fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// 请求运行时在本次回调结束后将指针捕获受控接管至指定节点。
    ///
    /// 委托至 [`InputRouter::grab_capture`]；若此前已有其他节点持有捕获，
    /// 运行时会向原持有者派发 [`AppEvent::PointerCancel`] 避免状态粘滞。
    pub fn request_capture(&mut self, node: u64) {
        self.request_capture = Some(CaptureRequest::Grab(node));
    }

    /// 请求运行时在本次回调结束后受控释放当前指针捕获。
    ///
    /// 委托至 [`InputRouter::release_capture`] 并同步刷新悬停与光标状态。
    pub fn release_capture(&mut self) {
        self.request_capture = Some(CaptureRequest::Release);
    }

    /// 返回当前窗口持有的拖拽会话仲裁类别快照。
    #[must_use]
    pub const fn active_drag_kind(&self) -> ActiveDragKind {
        self.active_drag_kind
    }

    /// 零拷贝只读访问当前窗口单一事实源的全局拖拽状态快照。
    #[must_use]
    pub const fn global_drag_state(&self) -> &GlobalDragState {
        &self.global_drag_state
    }

    /// 查询最近一次数据拖拽（OS 外部或应用内）是否已被框架内置控件（如 `PathPicker`）消费。
    #[must_use]
    pub const fn last_drag_consumed_by_widget(&self) -> bool {
        self.last_drag_consumed_by_widget
    }

    /// 开启进程内数据拖拽会话并写入结构化只读载荷摘要（零磁盘 I/O）。
    ///
    /// 若已有其他活跃拖拽会话占据仲裁槽位则返回 [`DragConflict`]。
    pub fn begin_data_drag(&mut self, summary: DragPayloadSummary) -> Result<(), DragConflict> {
        let requested = ActiveDragKind::DataDrag {
            source_window: Some(unbound_workspace::WindowId::new(0)),
            is_external: false,
        };
        if self.active_drag_kind.is_active() {
            return Err(DragConflict {
                active: self.active_drag_kind,
                requested,
            });
        }
        let cursor = self.pointer;
        self.active_drag_kind = requested;
        self.global_drag_state.kind = requested;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = Some(summary.clone());
        self.global_drag_state.cursor = Some([cursor.x, cursor.y]);
        self.global_drag_state.effect = DropEffect::Copy;
        self.global_drag_state.guard_phase = DragGuardPhase::Arming;
        self.global_drag_state.hovered_target = None;
        self.data_drag_requests.push(DataDragRequest::Begin {
            summary,
            cursor: Some(cursor),
            effect: DropEffect::Copy,
        });
        Ok(())
    }

    /// 正常结束当前活跃的进程内数据拖拽会话。
    pub fn end_data_drag(&mut self) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        self.active_drag_kind = ActiveDragKind::None;
        self.global_drag_state.kind = ActiveDragKind::None;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = DropEffect::None;
        self.global_drag_state.guard_phase = DragGuardPhase::Idle;
        self.global_drag_state.hovered_target = None;
        self.data_drag_requests.push(DataDragRequest::End);
        true
    }

    /// 立即取消当前活跃的数据拖拽会话并清除边缘自动滚动租约。
    pub fn cancel_data_drag(&mut self) -> bool {
        if !self.active_drag_kind.is_data_drag() {
            return false;
        }
        self.active_drag_kind = ActiveDragKind::None;
        self.global_drag_state.kind = ActiveDragKind::None;
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.global_drag_state.payload = None;
        self.global_drag_state.cursor = None;
        self.global_drag_state.effect = DropEffect::None;
        self.global_drag_state.guard_phase = DragGuardPhase::Idle;
        self.global_drag_state.hovered_target = None;
        self.clear_edge_autoscroll();
        self.data_drag_requests.push(DataDragRequest::Cancel);
        true
    }

    /// 请求开启 `ActiveDragKind::MarqueeSelect` 框选拖拽会话锁。
    ///
    /// 若已有其他活跃拖拽会话占据仲裁槽位则返回 [`DragConflict`]。
    pub fn begin_marquee_select(&mut self, region_id: u64) -> Result<(), DragConflict> {
        let requested = ActiveDragKind::MarqueeSelect {
            window_id: unbound_workspace::WindowId::new(0),
            region_id,
        };
        if self.active_drag_kind.is_active() {
            return Err(DragConflict {
                active: self.active_drag_kind,
                requested,
            });
        }
        self.active_drag_kind = requested;
        self.marquee_drag_request = Some(MarqueeDragRequest::Begin(region_id));
        Ok(())
    }

    /// 请求正常提交结束与 `region_id` 匹配的框选拖拽会话锁。
    pub fn finish_marquee_select(&mut self, region_id: u64) -> bool {
        if matches!(
            self.active_drag_kind,
            ActiveDragKind::MarqueeSelect {
                region_id: active_id,
                ..
            } if active_id == region_id
        ) {
            self.active_drag_kind = ActiveDragKind::None;
            self.marquee_drag_request = Some(MarqueeDragRequest::Finish(region_id));
            true
        } else {
            false
        }
    }

    /// 请求立即取消当前活跃的框选拖拽会话锁并清除边缘自动滚动租约。
    pub fn cancel_marquee_select(&mut self) -> bool {
        if self.active_drag_kind.is_marquee_select() {
            self.active_drag_kind = ActiveDragKind::None;
            self.marquee_drag_request = Some(MarqueeDragRequest::Cancel);
            self.clear_edge_autoscroll();
            true
        } else {
            false
        }
    }

    /// 请求开启 `ActiveDragKind::ItemReorder` 可重排卡片拖拽会话锁。
    ///
    /// 若已有其他活跃拖拽会话占据仲裁槽位则返回 [`DragConflict`]。
    pub fn begin_item_reorder(&mut self, list_id: u64, item_id: u64) -> Result<(), DragConflict> {
        let requested = ActiveDragKind::ItemReorder {
            window_id: unbound_workspace::WindowId::new(0),
            list_id,
            item_id,
        };
        if self.active_drag_kind.is_active() {
            return Err(DragConflict {
                active: self.active_drag_kind,
                requested,
            });
        }
        self.active_drag_kind = requested;
        self.item_reorder_drag_request = Some(ItemReorderDragRequest::Begin { list_id, item_id });
        Ok(())
    }

    /// 请求正常提交结束与 `(list_id, item_id)` 匹配的可重排卡片拖拽会话锁。
    pub fn finish_item_reorder(&mut self, list_id: u64, item_id: u64) -> bool {
        if matches!(
            self.active_drag_kind,
            ActiveDragKind::ItemReorder {
                list_id: active_list,
                item_id: active_item,
                ..
            } if active_list == list_id && active_item == item_id
        ) {
            self.active_drag_kind = ActiveDragKind::None;
            self.item_reorder_drag_request =
                Some(ItemReorderDragRequest::Finish { list_id, item_id });
            true
        } else {
            false
        }
    }

    /// 请求立即取消当前活跃的可重排卡片拖拽会话锁并清除边缘自动滚动租约。
    pub fn cancel_item_reorder(&mut self) -> bool {
        if self.active_drag_kind.is_item_reorder() {
            self.active_drag_kind = ActiveDragKind::None;
            self.item_reorder_drag_request = Some(ItemReorderDragRequest::Cancel);
            self.clear_edge_autoscroll();
            true
        } else {
            false
        }
    }

    /// 请求运行时在布局求解后将 `target` 自动滚入所属滚动容器的安全视口（`BringIntoView`）。
    pub fn request_bring_into_view(&mut self, target: u64) {
        self.request_bring_into_view = Some(target);
    }

    /// 清除当前活跃的拖拽与指针捕获状态，避免释放事件丢失后粘滞。
    pub fn cancel_drag(&mut self) {
        self.pressed = None;
        self.request_cancel_drag = true;
    }

    /// 请求多窗口协调器按给定配置与可选定位策略打开幽灵窗或悬浮浮岛。
    pub fn open_floating_window(
        &mut self,
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::OpenFloatingWindow { config, placement });
    }

    /// 请求多窗口协调器按给定配置、可选定位策略与关联 `tag` 打开幽灵窗或悬浮浮岛。
    pub fn open_floating_window_with_tag(
        &mut self,
        config: unbound_platform::WindowConfig,
        placement: Option<unbound_platform::FloatingPlacementStrategy>,
        tag: u64,
    ) {
        self.pending_window_commands
            .push(WindowCommand::OpenFloatingWindowWithTag {
                config,
                placement,
                tag,
            });
    }

    /// 请求以无激活方式显示或隐藏指定浮窗。
    pub fn set_window_visible_no_activate(
        &mut self,
        id: unbound_platform::WindowId,
        visible: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowVisibleNoActivate { id, visible });
    }

    /// 请求热切换指定浮窗的置顶状态。
    pub fn set_window_always_on_top(&mut self, id: unbound_platform::WindowId, topmost: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowAlwaysOnTop { id, topmost });
    }

    /// 请求热切换指定浮窗的鼠标穿透状态。
    pub fn set_window_click_through(
        &mut self,
        id: unbound_platform::WindowId,
        click_through: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowClickThrough { id, click_through });
    }

    /// 请求更新指定浮窗的屏幕物理外框矩形。
    pub fn set_window_outer_rect(
        &mut self,
        id: unbound_platform::WindowId,
        rect: unbound_platform::ScreenRect,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetWindowOuterRect { id, rect });
    }

    /// 请求将指定浮窗按边缘阈值吸附至所属显示器工作区边界。
    pub fn snap_floating_window(
        &mut self,
        id: unbound_platform::WindowId,
        desired: unbound_platform::ScreenRect,
        snap_threshold: i32,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SnapFloatingWindow {
                id,
                desired,
                snap_threshold,
            });
    }

    /// 请求关闭指定标识的幽灵窗或悬浮浮岛。
    pub fn close_floating_window(&mut self, id: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::CloseFloatingWindow(id));
    }

    /// Returns the platform window identifier associated with this runtime context.
    #[must_use]
    pub const fn window_id(&self) -> unbound_platform::WindowId {
        self.window_id
    }

    /// 返回当前窗口是否处于完全遮挡态（例如被其他不透明窗口覆盖或被虚拟桌面隐藏）。
    #[must_use]
    pub const fn is_window_occluded(&self) -> bool {
        self.window_occluded
    }

    /// Returns the host window outer top-left position in physical screen coordinates.
    #[must_use]
    pub const fn outer_position(&self) -> (i32, i32) {
        (self.window_outer_bounds.x, self.window_outer_bounds.y)
    }

    /// Returns the host window outer frame bounds in physical screen coordinates.
    #[must_use]
    pub const fn outer_bounds(&self) -> unbound_platform::ScreenRect {
        self.window_outer_bounds
    }

    /// 返回宿主窗口在非最大化普通状态下的外框物理矩形（最大化前记录或来自 Win32 `GetWindowPlacement`）。
    #[must_use]
    pub const fn normal_bounds(&self) -> Option<unbound_platform::ScreenRect> {
        self.window_normal_bounds
    }

    /// 当前是否正处于 IME 组合预编辑态。
    #[must_use]
    pub const fn ime_preedit_active(&self) -> bool {
        self.ime_preedit_active
    }

    /// 当前焦点节点是否处于文本编辑激活态（含密码框、IME 组合态或显式 `TextInput` 作用域）。
    #[must_use]
    pub const fn is_text_input_active(&self) -> bool {
        self.ime_preedit_active
            || self.text_input_key_context
            || self.focused_text_input_mode.is_active()
    }

    /// 当前窗口与聚焦节点是否允许启用平台 IME 输入法。
    #[must_use]
    pub const fn is_ime_allowed(&self) -> bool {
        if !self.window_focused {
            return false;
        }
        match self.focused_text_input_mode {
            TextInputMode::Active { ime_allowed, .. } => ime_allowed,
            TextInputMode::None => self.text_input_key_context,
        }
    }

    /// 当前是否正处于 IME 组合预编辑态。
    #[must_use]
    pub const fn is_ime_composing(&self) -> bool {
        self.ime_preedit_active
    }

    /// 返回当前聚焦节点声明的 [`TextInputMode`]。
    #[must_use]
    pub const fn text_input_mode(&self) -> TextInputMode {
        self.focused_text_input_mode
    }

    /// Returns physical screen geometry snapshots for all registered windows in this process.
    #[must_use]
    pub fn all_window_geometries(&self) -> &[WindowGeometry] {
        &self.all_window_geometries
    }

    /// 设置当前窗口是否显式允许作为跨窗停靠拖拽的落点目标（默认 `true`）。
    pub fn set_dock_drop_enabled(&mut self, enabled: bool) {
        self.dock_drop_enabled = enabled;
    }

    /// 返回当前窗口是否显式允许作为跨窗停靠拖拽的落点目标（默认 `true`）。
    #[must_use]
    pub const fn dock_drop_enabled(&self) -> bool {
        self.dock_drop_enabled
    }

    /// 返回当前运行期缓存的多显示器物理工作区与 DPI 缩放快照（供多屏混合 DPI 场景直通 `DragDpiConverter::from_monitors`）。
    #[must_use]
    pub fn monitor_work_areas(&self) -> &[unbound_platform::MonitorWorkArea] {
        &self.monitor_work_areas
    }

    /// Hit-tests all visible, non-click-through windows in this process at physical screen coordinates.
    #[must_use]
    pub fn window_at_screen_pos(
        &self,
        screen_x: i32,
        screen_y: i32,
    ) -> Option<unbound_platform::WindowId> {
        if !self.all_window_geometries.is_empty() {
            return self
                .all_window_geometries
                .iter()
                .find(|geom| {
                    geom.visible
                        && !geom.click_through
                        && geom.contains_screen_pos(screen_x, screen_y)
                })
                .map(|geom| geom.id);
        }
        let b = self.window_outer_bounds;
        let in_x = i64::from(screen_x) >= i64::from(b.x)
            && i64::from(screen_x) < i64::from(b.x) + i64::from(b.width);
        let in_y = i64::from(screen_y) >= i64::from(b.y)
            && i64::from(screen_y) < i64::from(b.y) + i64::from(b.height);
        if in_x && in_y && !b.is_empty() {
            Some(self.window_id)
        } else {
            None
        }
    }

    /// Requests the coordinator to show, move, or hide the cross-screen drag proxy ghost window.
    pub fn sync_drag_proxy_ghost(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SyncDragProxyGhost {
                title: title.into(),
                screen_rect,
                visible,
            });
    }

    /// Requests the coordinator to show, move, or update the transparent `DragProxy` window
    /// with a full composite payload (preview snapshot/texture, multi-select count badge, and `DragFeedbackHud`).
    pub fn sync_drag_proxy_composite(
        &mut self,
        title: impl Into<String>,
        screen_rect: unbound_platform::ScreenRect,
        visible: bool,
        content: DragProxyContent,
    ) {
        self.pending_window_commands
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

    /// Requests the coordinator to close the cross-screen drag proxy ghost window.
    pub fn close_drag_proxy_ghost(&mut self) {
        self.pending_window_commands
            .push(WindowCommand::CloseDragProxyGhost);
    }

    /// Requests the multi-window coordinator to move a specific target window's outer origin in physical screen coordinates.
    pub fn set_target_window_outer_position(
        &mut self,
        target: unbound_platform::WindowId,
        x: i32,
        y: i32,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetOuterPosition { target, x, y });
    }

    /// Requests the multi-window coordinator to show or hide a specific target window without stealing focus.
    pub fn set_target_window_visible(&mut self, target: unbound_platform::WindowId, visible: bool) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetVisible { target, visible });
    }

    /// 请求多窗协调器更新指定目标窗口的自动内容护盾触发策略。
    pub fn set_target_content_shield_policy(
        &mut self,
        target: unbound_platform::WindowId,
        policy: unbound_platform::WindowContentShieldPolicy,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetContentShieldPolicy { target, policy });
    }

    /// 请求多窗协调器切换指定目标窗口的内容护盾激活态。
    pub fn set_target_content_shield_active(
        &mut self,
        target: unbound_platform::WindowId,
        active: bool,
        iconic_placeholder: Option<unbound_platform::IconicPlaceholderSpec>,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetContentShieldActive {
                target,
                active,
                iconic_placeholder,
            });
    }

    /// 请求多窗协调器切换指定目标窗口的保捕获视觉隐身状态（绝不触发 `SW_HIDE` 破坏鼠标捕获）。
    pub fn set_target_window_visual_stealth(
        &mut self,
        target: unbound_platform::WindowId,
        stealth: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetVisualStealth { target, stealth });
    }

    /// 请求多窗协调器设置指定目标窗口的保捕获视觉不透明度（`0.0..=1.0`，用于拖拽分屏预览期间半透明跟随）。
    pub fn set_target_window_visual_opacity(
        &mut self,
        target: unbound_platform::WindowId,
        opacity: f32,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetVisualOpacity { target, opacity });
    }

    /// 请求多窗协调器切换指定目标窗口（含阶段 1 临时活窗与浮窗）的鼠标穿透状态。
    pub fn set_target_window_click_through(
        &mut self,
        target: unbound_platform::WindowId,
        click_through: bool,
    ) {
        self.pending_window_commands
            .push(WindowCommand::SetTargetClickThrough {
                target,
                click_through,
            });
    }

    /// Requests the multi-window coordinator to activate and bring a specific target window to the foreground.
    pub fn activate_target_window(&mut self, target: unbound_platform::WindowId) {
        self.pending_window_commands
            .push(WindowCommand::ActivateTargetWindow { target });
    }

    /// 只读查询指定外部 GPU 视口当前已绑定的 Bindless 纹理槽位索引。
    #[must_use]
    pub fn viewport_slot(&self, id: unbound_gpu::ViewportId) -> Option<u32> {
        self.custom_viewport_slots.get(&id).copied()
    }

    /// 请求停止当前指针或滚轮事件继续传播，可靠抑制中键自动滚动与父级 `ScrollArea` 滚轮冒泡。
    pub fn stop_pointer_propagation(&mut self) {
        self.pointer_propagation_stopped = true;
    }

    /// 动态调整指定自定义 GPU 视口的渲染分辨率倍率，由运行时在下一帧轻量同步。
    pub fn set_viewport_render_scale(&mut self, id: unbound_gpu::ViewportId, render_scale: f32) {
        self.pending_viewport_render_scales.push((id, render_scale));
    }

    /// 在运行期动态注册指定自定义视口的 [`unbound_gpu::CustomViewportPass`] 工厂
    /// （单窗、多窗与离屏宿主通用，且自动参与 `DeviceLost` 确定性重放）。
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
    }

    /// 在运行期动态注销指定自定义视口的 [`unbound_gpu::CustomViewportPass`]，触发 `on_detach` 并从重放列表移除。
    pub fn unregister_viewport_pass(&mut self, id: unbound_gpu::ViewportId) {
        self.pending_viewport_pass_ops
            .push(ViewportPassOp::Unregister { id });
    }
}

pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}
