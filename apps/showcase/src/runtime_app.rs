//! 作为通用 [`Application`] 实现的自举外壳。
//!
//! showcase 不再是特例：`GalleryApp` *就是*应用本身，运行时拥有指针路由器、
//! 焦点管理器与场景收集器。曾经夹在中间的适配器——以及随之而来的第二个路由器——已移除。
//! 本模块仅将运行时的已解析事件转换为外壳方法调用，并将完成的场景发布到运行时的收集中，
//! 使 showcase 与第三方应用走完全相同的帧管线。
//!
//!
//!

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, LayoutQuery,
    LifecycleEvent, Locale, Modifiers as AppModifiers, ViewBuilder, WindowClosePolicy,
    WindowCommand as RuntimeWindowCommand,
};
use unbound_backdrop::{BackdropSource, MaterialKind};
use unbound_gpu::atlas::{AtlasKind, AtlasUpload};
use unbound_input::FocusCause;
use unbound_platform::{
    Modifiers, PlatformKey, TrayConfig, TrayEvent, TrayNotificationSeverity, TrayThemeMode,
};
use unbound_theme::{ThemeKind, ThemePreference};

use unbound_input::PointerButton;
use unbound_math::Vec2;

use crate::pages::PageId;
use crate::shell::{
    CONTENT_SCROLL_AREA_ID, ClipboardRequest, GalleryApp, Interaction, LIST_SCROLL_AREA_IDS,
    NAV_SCROLL_AREA_ID, PARITY_LIST_SCROLL_AREA_ID, WindowCommand as ShellWindowCommand,
};
use crate::standalone_demo::{StandaloneDemoApp, StandaloneDemoKind};
use crate::target::{self, Target};
use unbound_widgets::search_box_scroll_node;

/// 安装产物后台探测与批量变更完成后的自定义事件唤醒标识。
const INSTALL_ARTIFACTS_WAKE_EVENT_ID: u64 = 0x5348_494E_5354_0001;

/// 由 [`unbound_app::AppRuntime`] 驱动的 showcase 外壳。
///
/// 该别名让窗口宿主和测试保持相同的类型名，而类型本身即外壳。
///
pub type GalleryRuntime = GalleryApp;

/// 多态窗口应用：主展厅窗口与独立旗舰演示窗口共享同一 [`unbound_app::MultiWindowCoordinator`]。
pub enum ShowcaseWindowApp {
    /// 主展厅窗口。
    Gallery(Box<GalleryApp>),
    /// 独立旗舰演示窗口。
    Standalone(Box<StandaloneDemoApp>),
}

impl Application for ShowcaseWindowApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        match self {
            Self::Gallery(app) => app.init(ctx),
            Self::Standalone(app) => app.init(ctx),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match self {
            Self::Gallery(app) => {
                app.window_maximized = ctx.window_maximized;
                let outcome = app.reduce(state, event, ctx);
                // 仅在多窗口协调器托管的 `ShowcaseWindowApp` 路径下排空三键命令，
                // 保持单测直接调用 `GalleryApp::take_window_command()` 的既有契约。
                if let Some(cmd) = app.take_window_command() {
                    match cmd {
                        ShellWindowCommand::Minimize => {
                            ctx.push_window_command(RuntimeWindowCommand::Minimize);
                        }
                        ShellWindowCommand::ToggleMaximize => {
                            ctx.push_window_command(RuntimeWindowCommand::ToggleMaximize);
                        }
                        ShellWindowCommand::Close => {
                            ctx.push_window_command(RuntimeWindowCommand::Close);
                        }
                    }
                }
                outcome
            }
            Self::Standalone(app) => app.reduce(state, event, ctx),
        }
    }

    fn lifecycle(&mut self, state: &mut Self::State, event: LifecycleEvent) -> DirtyFlags {
        match self {
            Self::Gallery(app) => app.lifecycle(state, event),
            Self::Standalone(app) => app.lifecycle(state, event),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        match self {
            Self::Gallery(app) => {
                app.window_maximized = view.ctx.window_maximized;
                app.view(state, view);
            }
            Self::Standalone(app) => app.view(state, view),
        }
    }

    fn on_after_layout(
        &mut self,
        state: &mut Self::State,
        layout: &LayoutQuery<'_>,
        ctx: &mut AppContext,
    ) -> DirtyFlags {
        match self {
            Self::Gallery(app) => app.on_after_layout(state, layout, ctx),
            Self::Standalone(app) => app.on_after_layout(state, layout, ctx),
        }
    }

    fn snapshot_state(&self, state: &Self::State) -> Option<Arc<dyn Any>> {
        match self {
            Self::Gallery(app) => app.snapshot_state(state),
            Self::Standalone(app) => app.snapshot_state(state),
        }
    }

    fn restore_state(&mut self, state: &mut Self::State, snapshot: &dyn Any) {
        match self {
            Self::Gallery(app) => app.restore_state(state, snapshot),
            Self::Standalone(app) => app.restore_state(state, snapshot),
        }
    }

    fn on_app_exit(&mut self, state: &mut Self::State, ctx: &mut AppContext) {
        match self {
            Self::Gallery(app) => Application::on_app_exit(&mut **app, state, ctx),
            Self::Standalone(app) => Application::on_app_exit(&mut **app, state, ctx),
        }
    }
}

impl GalleryApp {
    /// 外壳引用，供窗口宿主使用。
    #[must_use]
    pub fn shell(&self) -> &Self {
        self
    }

    /// 可变外壳引用，用于访问运行时不拥有的部分。
    pub fn shell_mut(&mut self) -> &mut Self {
        self
    }

    /// 便捷切换至 `CustomViewport` 组件详情页（供无头截图与离屏渲染测试使用）。
    pub fn open_custom_viewport_page(&mut self) {
        self.state
            .navigate_to_component(unbound_widgets::WidgetCatalogId::CustomViewport);
    }

    /// 便捷设置 `CustomViewport` 组件详情页的指定旋钮值（供无头截图与离屏渲染测试使用）。
    pub fn set_custom_viewport_knob(&mut self, knob_index: usize, value: f32) {
        let card = crate::pages::components::component_card_index(
            unbound_widgets::WidgetCatalogId::CustomViewport,
        );
        self.state
            .set_knob(PageId::Components, card, knob_index, value);
    }

    /// 同步展厅 `CustomViewport` 演示页的自定义 Pass 工厂注册与参数快照。
    pub fn sync_custom_viewport_ops(&mut self, ctx: &mut AppContext) {
        let vp_id = self.state.custom_viewport.viewport_id;
        if !self.is_custom_viewport_active() {
            if self.state.custom_viewport.registered {
                ctx.unregister_viewport_pass(vp_id);
                self.state.custom_viewport.reset_gpu_sync();
            }
            return;
        }

        let knobs = self.state.custom_viewport_knobs();
        let is_dark = crate::theme::is_dark(self.state.theme);
        if let Ok(mut guard) = self.state.custom_viewport.pass_state.lock() {
            guard.palette = knobs.palette;
            guard.msaa = knobs.msaa;
            guard.transparent_bg = knobs.transparent_bg;
            guard.is_dark = is_dark;
        }
        ctx.set_viewport_render_scale(vp_id, knobs.render_scale);

        let desired_config = (knobs.msaa, knobs.transparent_bg, is_dark);
        if !self.state.custom_viewport.registered
            || self.state.custom_viewport.registered_config != Some(desired_config)
        {
            let shared = std::sync::Arc::clone(&self.state.custom_viewport.pass_state);
            let vram = std::sync::Arc::clone(&self.state.custom_viewport.vram_bytes);
            let attaches = std::sync::Arc::clone(&self.state.custom_viewport.attach_count);
            ctx.register_viewport_pass_factory(vp_id, move || {
                Box::new(
                    crate::custom_viewport_pass::ShowcaseCustomViewportPass::new(
                        vp_id,
                        std::sync::Arc::clone(&shared),
                        std::sync::Arc::clone(&vram),
                        std::sync::Arc::clone(&attaches),
                    ),
                )
            });
            self.state.custom_viewport.registered = true;
            self.state.custom_viewport.registered_config = Some(desired_config);
        }
    }

    /// 处理 `CustomViewport` 覆盖层 HUD 按钮点击，返回是否已消费。
    fn handle_custom_viewport_hud_click(&mut self, node: u64, ctx: &mut AppContext) -> bool {
        if !self.is_custom_viewport_active() {
            return false;
        }
        if node == unbound_app::ui_key!("showcase_custom_vp_hud_palette") {
            let next_palette = match self.state.custom_viewport_knobs().palette {
                crate::custom_viewport_pass::ShowcaseViewportPalette::Aurora => 1.0,
                crate::custom_viewport_pass::ShowcaseViewportPalette::Sunset => 2.0,
                crate::custom_viewport_pass::ShowcaseViewportPalette::Emerald => 3.0,
                crate::custom_viewport_pass::ShowcaseViewportPalette::Mono => 0.0,
            };
            self.set_custom_viewport_knob(
                crate::pages::components::canvas_graph_and_devtools::CUSTOM_VP_KNOB_PALETTE,
                next_palette,
            );
            self.state.custom_viewport.hud_clicks =
                self.state.custom_viewport.hud_clicks.saturating_add(1);
            self.sync_custom_viewport_ops(ctx);
            self.state.bump();
            return true;
        }
        if node == unbound_app::ui_key!("showcase_custom_vp_hud_step") {
            self.state.custom_viewport.advance_phase(0.6);
            self.state.custom_viewport.hud_clicks =
                self.state.custom_viewport.hud_clicks.saturating_add(1);
            self.state.bump();
            return true;
        }
        false
    }
}

impl Application for GalleryApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        // 初始化即解析默认后景计划，后续每帧再跟随选择变化。
        self.sync_backdrop_plan();
        ctx.set_backdrop_strength(self.state.backdrop_strength);
        ctx.theme = crate::theme::kind(self.state.theme);
        crate::pages::settings::sync_effective_backdrop_to_showcase(&mut self.state, ctx);
        ctx.set_locale_enum(self.state.locale);
        let devtools_policy =
            unbound_settings::store_devtools_policy(self.state.settings_controller.store());
        ctx.set_devtools_policy(devtools_policy);
        self.mount_default_tray(ctx);
        let _ = self
            .updater
            .on_startup(self.state.settings_controller.view_state_mut());
        if let Some(sender) = ctx.event_sender() {
            self.install_artifacts
                .set_wake_callback(Some(Arc::new(move || {
                    let _ = sender.send_custom(INSTALL_ARTIFACTS_WAKE_EVENT_ID, String::new());
                })));
        }
        if !self.install_artifacts_preview_locked {
            let _ = self.install_artifacts.start_probe();
        }
        let _ = self.sync_install_artifacts_to_settings();
        // 若启动时即停留在 `CustomViewport` 组件页（例如 `--shot` 或 L3 离屏测试），
        // 在初始化阶段同步注册自定义 Pass 工厂，确保首帧即完成离屏渲染。
        self.sync_custom_viewport_ops(ctx);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        self.set_effective_scale(ctx.effective_scale());
        self.state
            .list_transitions
            .borrow_mut()
            .set_motion_policy(ctx.motion_policy);
        self.shift_held = ctx.modifiers.shift;
        let prev_revision = self.state.revision;
        let mut is_tick_event = false;
        let mut stop_propagation = false;
        let mut tick_moved = false;
        let mut tick_needs_layout = false;
        let prev_content = self.state.content_scroll;
        let prev_nav = self.nav_view.scroll_offset;
        let prev_lists = self.state.demo.list_scroll;
        let prev_parity = self.state.parity_inspector.list_scroll;
        let prev_search_scroll = self.state.search.scroll_offset_y;
        match event {
            AppEvent::PointerMove { pos, .. } => {
                self.pointer_move(pos);
                self.sync_tooltip_hover(ctx.hovered, ctx);
            }
            AppEvent::PointerDown {
                pos,
                target,
                button,
                ..
            } => {
                // 对齐 Chrome / ADR-0056：普通左键热区不吞中键按下，让运行时 `AutoscrollController`
                // 统一接管侧边栏、组件页与列表卡片的中键自动滚动。
                if button == PointerButton::Left
                    && target.is_none()
                    && pos.y < crate::layout_tree::TOP_BAR_HEIGHT
                {
                    ctx.push_window_command(RuntimeWindowCommand::StartDrag);
                } else if button == PointerButton::Left
                    && target == Some(unbound_app::ui_key!("showcase_custom_viewport"))
                {
                    self.state.custom_viewport.viewport_clicks =
                        self.state.custom_viewport.viewport_clicks.saturating_add(1);
                    self.state.bump();
                } else if button != PointerButton::Middle {
                    self.pointer_down(pos, target, button);
                }
            }
            AppEvent::PointerUp { pos, button, .. } => {
                if button == PointerButton::Left {
                    let handled = (self.state.active_page == PageId::PathPicker
                        && crate::pages::path_picker::handle_path_picker_pointer_up(
                            pos,
                            &mut self.state,
                            ctx,
                        ))
                        || (self.state.active_page == PageId::DagTable
                            && crate::pages::dag_table::handle_dag_table_pointer_up(
                                &mut self.state,
                            ));
                    if !handled {
                        self.pointer_up(pos);
                    }
                }
            }
            // 释放仅结束拖拽；运行时会单独上报点击，且仅当按压从未转为拖拽时才上报。
            // 第三次及之后的连击由 `count` 标出，此时按“全选”处理而不是重新定位插入符。
            AppEvent::Click { node, pos, count } => {
                if count >= 3 {
                    if let Some(target) = target::decode(node) {
                        self.triple_click_editor(target);
                    }
                } else if self.handle_shell_updater_click(node, ctx) {
                } else if self.state.active_page == PageId::Settings {
                    match crate::pages::settings::handle_settings_click(
                        node,
                        &mut self.state,
                        ctx,
                        &mut self.updater,
                        &self.install_artifacts,
                    ) {
                        crate::pages::settings::SettingsClickOutcome::Handled => {
                            self.sync_backdrop_plan();
                        }
                        crate::pages::settings::SettingsClickOutcome::HostAction(action) => {
                            self.sync_backdrop_plan();
                            self.handle_updater_host_action(action, ctx);
                        }
                        crate::pages::settings::SettingsClickOutcome::NotHandled => {
                            if !self.handle_custom_viewport_hud_click(node, ctx) {
                                self.click(node, pos);
                            }
                        }
                    }
                } else if !(self.state.active_page == PageId::PathPicker
                    && crate::pages::path_picker::handle_path_picker_click(
                        node,
                        &mut self.state,
                        ctx,
                    ))
                    && !(self.state.active_page == PageId::DagTable
                        && crate::pages::dag_table::handle_dag_table_click(node, &mut self.state))
                    && !self.handle_custom_viewport_hud_click(node, ctx)
                {
                    self.click(node, pos);
                }
                // 上下文菜单的剪切/复制/粘贴由点击触发，必须在此同步排空
                // 宿主剪贴板请求，否则复制不会写入、粘贴要等到下一次按键。
                self.drain_clipboard(ctx);
            }
            // 一旦指针越过拖拽阈值（drag slop），路由器就会停止发送 `PointerMove`，
            // 改为发送 `DragStart`/`Drag`。它们携带相同的位置，因此外壳的捕获拖拽
            // （滚动条抓取、滑块、画布平移、框选、卡片重排）会像越过阈值前一样继续跟随指针。
            //
            //
            AppEvent::DragStart { node, pos, .. } => {
                let handled = if self.state.active_page == PageId::PathPicker {
                    crate::pages::path_picker::handle_path_picker_drag_start(
                        node,
                        pos,
                        &mut self.state,
                        ctx,
                    )
                } else if self.state.active_page == PageId::DagTable {
                    crate::pages::dag_table::handle_dag_table_drag_start(node, pos, &mut self.state)
                } else if self.state.active_page == PageId::Settings {
                    match crate::pages::settings::handle_settings_drag(
                        node,
                        &mut self.state,
                        ctx,
                        &mut self.updater,
                        &self.install_artifacts,
                    ) {
                        crate::pages::settings::SettingsClickOutcome::Handled => {
                            self.sync_backdrop_plan();
                            true
                        }
                        crate::pages::settings::SettingsClickOutcome::HostAction(action) => {
                            self.sync_backdrop_plan();
                            self.handle_updater_host_action(action, ctx);
                            true
                        }
                        crate::pages::settings::SettingsClickOutcome::NotHandled => false,
                    }
                } else {
                    false
                };
                if !handled {
                    self.pointer_move(pos);
                }
            }
            AppEvent::Drag { node, pos, .. } => {
                let handled = if (self.state.active_page == PageId::PathPicker
                    && crate::pages::path_picker::handle_path_picker_drag_move(
                        pos,
                        &mut self.state,
                        ctx,
                    ))
                    || (self.state.active_page == PageId::DagTable
                        && crate::pages::dag_table::handle_dag_table_drag_move(
                            pos,
                            &mut self.state,
                        )) {
                    true
                } else {
                    self.state.active_page == PageId::Settings
                        && match crate::pages::settings::handle_settings_drag(
                            node,
                            &mut self.state,
                            ctx,
                            &mut self.updater,
                            &self.install_artifacts,
                        ) {
                            crate::pages::settings::SettingsClickOutcome::Handled => {
                                self.sync_backdrop_plan();
                                true
                            }
                            crate::pages::settings::SettingsClickOutcome::HostAction(action) => {
                                self.sync_backdrop_plan();
                                self.handle_updater_host_action(action, ctx);
                                true
                            }
                            crate::pages::settings::SettingsClickOutcome::NotHandled => false,
                        }
                };
                if !handled {
                    self.pointer_move(pos);
                }
            }
            AppEvent::DoubleClick { node, pos } => {
                if node == 0 && pos.y < crate::layout_tree::TOP_BAR_HEIGHT {
                    ctx.push_window_command(RuntimeWindowCommand::ToggleMaximize);
                } else if self.state.active_page == PageId::DagTable
                    && crate::pages::dag_table::handle_dag_table_double_click(node, &mut self.state)
                {
                } else if let Some(target) = target::decode(node) {
                    self.double_click_editor(target, pos);
                    self.double_click_demo(target);
                }
            }
            AppEvent::ContextMenu { node, pos } => {
                if self.state.active_page == PageId::DagTable
                    && crate::pages::dag_table::handle_dag_table_context_menu(
                        node,
                        pos,
                        &mut self.state,
                    )
                {
                    stop_propagation = true;
                } else if self.state.active_page == PageId::Settings {
                    let (store, view_state, _) = self.state.settings_controller.parts_mut();
                    if let Some(target) =
                        unbound_settings::resolve_recent_accent_context_target(node, store)
                    {
                        unbound_settings::open_recent_accent_context_menu(
                            view_state,
                            target,
                            pos,
                            Some(node),
                        );
                        self.state.bump();
                        stop_propagation = true;
                    } else if let Some(target) =
                        unbound_settings::resolve_recent_picture_context_target(node, store)
                    {
                        unbound_settings::open_recent_picture_context_menu(
                            view_state,
                            target,
                            pos,
                            Some(node),
                        );
                        self.state.bump();
                        stop_propagation = true;
                    }
                } else if !self.is_custom_viewport_hit(pos)
                    && let Some(target) = target::decode(node)
                {
                    let clipboard_has_text = ctx.clipboard_get().is_some();
                    self.open_editor_menu(target, pos, clipboard_has_text);
                    if self.editor_menu_open() {
                        stop_propagation = true;
                    }
                }
            }
            AppEvent::Shortcut { .. } => {
                // 外壳尚未注册按键映射绑定；运行时会为已注册的应用解析快捷键。
                //
            }
            AppEvent::Wheel { pos, delta, .. } => {
                let menu_was_open = self.editor_menu_open();
                self.pointer_move(pos);
                if !menu_was_open
                    && (self.is_custom_viewport_hit(pos)
                        || (self.state.active_page == PageId::DagTable
                            && crate::pages::dag_table::handle_dag_table_wheel(
                                pos,
                                delta.y,
                                &mut self.state,
                            )))
                {
                    ctx.consume_scroll(delta);
                } else {
                    self.wheel(delta.y);
                    // 菜单打开时滚轮只关闭菜单，不得再滚动其下方的页面。
                    if !menu_was_open {
                        ctx.consume_scroll(delta);
                    }
                }
            }
            AppEvent::ScrollChanged { .. }
            | AppEvent::LogicalScrollRatioChanged { .. }
            | AppEvent::LogicalScrollWheel { .. } => {}
            AppEvent::Key {
                key,
                pressed,
                modifiers,
            } => {
                self.set_alt_held(modifiers.alt);
                if self.state.active_page == PageId::DagTable {
                    crate::pages::dag_table::update_dag_table_modifiers(
                        modifiers.ctrl || modifiers.meta,
                        modifiers.shift,
                        &mut self.state,
                    );
                }
                if pressed {
                    if self.state.active_page == PageId::DagTable
                        && matches!(key, AppKey::Up | AppKey::Down)
                    {
                        let delta = if matches!(key, AppKey::Up) { -1 } else { 1 };
                        let _ = crate::pages::dag_table::handle_dag_table_key_nav(
                            delta,
                            modifiers.shift,
                            &mut self.state,
                        );
                    } else if matches!(key, AppKey::Escape)
                        && self.state.active_page == PageId::PathPicker
                        && crate::pages::path_picker::handle_path_picker_cancel(
                            &mut self.state,
                            ctx,
                        )
                    {
                    } else if modifiers.ctrl && matches!(key, AppKey::Character('n' | 'N')) {
                        self.request_standalone_demo(StandaloneDemoKind::MultiWindow);
                    } else {
                        let key = platform_key(key);
                        let modifiers = platform_modifiers(modifiers);
                        self.key(&key, modifiers, ctx.focused_raw());
                        self.drain_clipboard(ctx);
                    }
                }
            }
            AppEvent::Text { text } => self.type_text(&text),
            AppEvent::Ime { update } => {
                self.apply_ime(&update);
                // IME 事件可能同时改变编辑缓冲区，需要同步排空宿主剪贴板请求。
                //
                self.drain_clipboard(ctx);
            }
            AppEvent::Resize { size } => {
                ctx.viewport = size;
            }
            AppEvent::Theme { kind } => {
                self.state.theme = kind;
                ctx.theme = kind;
                crate::pages::settings::sync_effective_backdrop_to_showcase(&mut self.state, ctx);
                self.sync_backdrop_plan();
                self.state.bump();
            }
            AppEvent::A11y {
                target,
                action,
                value,
            } => self.apply_a11y(target, action, value),
            AppEvent::Tick { dt } => {
                is_tick_event = true;
                let (moved, needs_layout) = self.tick_with_flags(dt);
                let vp_moved = false;
                let bridges_changed = self.state.settings_controller.poll_bridges();
                let updater_changed = self
                    .updater
                    .sync_to_settings(self.state.settings_controller.view_state_mut());
                let install_artifacts_changed = self.sync_install_artifacts_to_settings();
                let badge_animating = matches!(
                    self.updater.active_badge_state(self.updater_badge_phase),
                    unbound_widgets::UpdateStatusBadgeState::Downloading { .. }
                );
                if badge_animating {
                    self.updater_badge_phase =
                        (self.updater_badge_phase + dt * 0.85).rem_euclid(1.0);
                }
                if updater_changed || bridges_changed {
                    self.state.bump();
                }
                tick_moved = moved
                    || vp_moved
                    || bridges_changed
                    || updater_changed
                    || install_artifacts_changed
                    || badge_animating;
                tick_needs_layout = needs_layout;
            }
            AppEvent::UiScaleChanged { scale } => {
                // 缩放档位由 AppContext 统一吸附并激活 OSD 提示，同时反向回写内存态与设置页缩放。
                let applied = ctx.set_ui_scale(scale);
                self.state.custom_ui_scale = Some(applied);
                self.state.zoom_step = crate::pages::settings::nearest_zoom_step(applied);
                let _ = self.state.settings_controller.update_builtin(
                    unbound_settings::BuiltinModuleId::Display,
                    unbound_ui::settings::WriteUrgency::Discrete,
                    |data| {
                        data.display.ui_scale = applied;
                    },
                );
                self.state.bump();
            }
            AppEvent::LocaleChanged { locale } => {
                let parsed = Locale::resolve_tag_or_system(&locale);
                self.state.set_locale(parsed);
                ctx.set_locale_enum(parsed);
            }
            // 云母纹理已生成：仅当确有新纹理图像就绪时触发重建；
            // 无壁纸环境下后台失败落盘（None）时消费空结果并返回 NONE，避免空转触发全量重建。
            AppEvent::Custom { id, .. } if unbound_app::is_mica_ready_event(id) => {
                if !self.mica.has_ready_image_or_settle_empty() {
                    return EventOutcome::new(DirtyFlags::NONE);
                }
                self.state.bump();
            }
            // 最近背景图片异步缩略图就绪：触发下一帧重绘以提交并绘制新缩略图或失效占位态。
            AppEvent::Custom { id, .. }
                if unbound_settings::is_recent_picture_thumb_ready_event(id) =>
            {
                self.state.bump();
            }
            // 安装产物后台探测或批量变更完成：同步状态；仅在设置页激活且视图状态变化时触发重排。
            AppEvent::Custom { id, .. } if id == INSTALL_ARTIFACTS_WAKE_EVENT_ID => {
                let changed = self.sync_install_artifacts_to_settings();
                if !changed || self.state.active_page != PageId::Settings {
                    return EventOutcome::new(DirtyFlags::NONE);
                }
            }
            AppEvent::Timer { token } => {
                let _ = self.handle_tooltip_timer(token);
            }
            AppEvent::OverlayDismissed { node } => {
                if self.state.active_page == PageId::Settings
                    && node == unbound_settings::SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY
                {
                    let (_, view_state, _) = self.state.settings_controller.parts_mut();
                    if unbound_settings::dismiss_recent_accent_context_menu(view_state) {
                        self.state.bump();
                        stop_propagation = true;
                    }
                } else if self.state.active_page == PageId::Settings
                    && node == unbound_settings::SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY
                {
                    let (_, view_state, _) = self.state.settings_controller.parts_mut();
                    if unbound_settings::dismiss_recent_picture_context_menu(view_state) {
                        self.state.bump();
                        stop_propagation = true;
                    }
                }
            }
            AppEvent::ContextMenuAction { menu, path } => {
                if self.state.active_page == PageId::Settings
                    && menu == unbound_settings::SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY
                {
                    let (store, view_state, _) = self.state.settings_controller.parts_mut();
                    if let [item_index] = path.as_slice()
                        && let Some(ev) =
                            unbound_settings::activate_recent_accent_context_menu_action(
                                view_state,
                                store,
                                *item_index,
                            )
                    {
                        unbound_settings::apply_event(store, view_state, &ev);
                    }
                    self.state.bump();
                    stop_propagation = true;
                } else if self.state.active_page == PageId::Settings
                    && menu == unbound_settings::SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY
                {
                    let (store, view_state, _) = self.state.settings_controller.parts_mut();
                    if let [item_index] = path.as_slice()
                        && let Some(ev) =
                            unbound_settings::activate_recent_picture_context_menu_action(
                                view_state,
                                store,
                                *item_index,
                            )
                    {
                        unbound_settings::apply_event(store, view_state, &ev);
                    }
                    self.state.bump();
                    stop_propagation = true;
                }
            }
            AppEvent::FileHover { .. }
            | AppEvent::FileDrop { .. }
            | AppEvent::FileHoverCancelled
            | AppEvent::InboundDragPayload { .. }
            | AppEvent::ElevatedDragHover { .. }
            | AppEvent::ExternalDragFeedback(_)
            | AppEvent::FloatingWindowCreated { .. }
            | AppEvent::FloatingWindowClosed { .. }
            | AppEvent::ExternalFileDragFinished(_)
            | AppEvent::NativePopupDismissed { .. }
            | AppEvent::ContextMenuSliderChanged { .. }
            | AppEvent::ContextMenuQuickAction { .. }
            | AppEvent::ContextMenuSubmenuOpening { .. }
            | AppEvent::NodePointerMove { .. }
            | AppEvent::DragEnd { .. }
            | AppEvent::Moved { .. }
            | AppEvent::CloseRequested
            | AppEvent::WindowOccluded(_)
            | AppEvent::WindowMinimized(_)
            | AppEvent::WindowVisibilityChanged(_)
            | AppEvent::WindowFocused(true)
            | AppEvent::SystemAccentChanged { .. }
            | AppEvent::SystemTransparencyChanged { .. }
            | AppEvent::SystemSession(_)
            | AppEvent::SystemWallpaperChanged
            | AppEvent::DisplayTopologyChanged
            | AppEvent::MonitorChanged { .. }
            | AppEvent::VirtualDesktopChanged
            | AppEvent::Custom { .. }
            | AppEvent::Command { .. }
            | AppEvent::PathPickerDialogCompleted { .. }
            | AppEvent::PathCompletionReady { .. }
            | AppEvent::FocusChanged(_) => {}
            AppEvent::ModifiersChanged { modifiers } => {
                if self.state.active_page == PageId::DagTable {
                    crate::pages::dag_table::update_dag_table_modifiers(
                        modifiers.ctrl || modifiers.meta,
                        modifiers.shift,
                        &mut self.state,
                    );
                }
            }
            AppEvent::NodePointerEnter { node, .. } => {
                if self.state.active_page == PageId::DagTable {
                    let _ =
                        crate::pages::dag_table::handle_dag_table_node_enter(node, &mut self.state);
                }
                let policy = self.effective_icon_motion_policy();
                if self.icon_motions.on_node_pointer_enter(node, policy) {
                    self.sync_icon_motion_telemetry();
                    self.state.bump();
                }
            }
            AppEvent::NodePointerLeave { node, .. } => {
                if self.state.active_page == PageId::DagTable {
                    let _ =
                        crate::pages::dag_table::handle_dag_table_node_leave(node, &mut self.state);
                }
                let policy = self.effective_icon_motion_policy();
                if self.icon_motions.on_node_pointer_leave(node, policy) {
                    self.sync_icon_motion_telemetry();
                    self.state.bump();
                }
            }
            AppEvent::PointerCancel { .. } | AppEvent::WindowFocused(false) => {
                if self.state.active_page == PageId::PathPicker {
                    let _ =
                        crate::pages::path_picker::handle_path_picker_cancel(&mut self.state, ctx);
                }
                let policy = self.effective_icon_motion_policy();
                if self.icon_motions.on_hard_suppress_all(policy) {
                    self.sync_icon_motion_telemetry();
                }
                self.cancel_interactions();
            }
            AppEvent::Tray(tray_event) => {
                self.handle_tray_event(tray_event, ctx);
            }
        }

        // 当处于模块化设置页时，同步设置视图内搜索框与 Hex 颜色输入框的实时缓冲文本，
        // 并在切页进入「安装」模块时触发防抖的后台刷新。
        if self.state.active_page == PageId::PathPicker {
            let _ = crate::pages::path_picker::sync_path_picker_inputs(ctx, &mut self.state);
        }
        if self.state.active_page == PageId::Settings {
            let _ = crate::pages::settings::sync_settings_text_inputs(ctx, &mut self.state);
            if !self.install_artifacts_preview_locked {
                let now_ms = u64::try_from(self.install_artifacts_clock.elapsed().as_millis())
                    .unwrap_or(u64::MAX);
                let (_, view_state, registry) = self.state.settings_controller.parts_mut();
                if self
                    .install_artifacts
                    .poll_view_enter_refresh(view_state, registry, now_ms)
                {
                    self.install_artifacts_revision = self.install_artifacts.revision();
                    self.state.bump();
                }
            }
        }

        // 轮询零锁急救回调信号；若状态、待发通知或隐藏请求发生变更，立即同步托管托盘后端。
        let rescue_updated = self.poll_tray_rescue_signals(ctx);
        if self.state.revision != prev_revision
            || self.state.tray.pending_notification
            || self.state.tray.pending_hide_window
            || rescue_updated
        {
            self.sync_tray(ctx);
        }

        // 若外壳内部点击（如标题栏语言下拉菜单或 i18n 沙盒按钮）切换了语言，将其同步至 AppContext。
        if ctx.locale() != self.state.locale {
            ctx.set_locale_enum(self.state.locale);
        }
        // 若后景对照页或其他外壳入口更新了后景强度，将其同步至 AppContext。
        if (ctx.backdrop_strength() - self.state.backdrop_strength).abs() > f32::EPSILON {
            ctx.set_backdrop_strength(self.state.backdrop_strength);
        }

        if let Some(node) = self.take_focus_request() {
            ctx.request_focus = Some((node, FocusCause::Programmatic));
        }
        if self.take_blur_request() {
            ctx.request_blur = true;
        }
        self.sync_tooltip_timer(ctx);
        // 将外壳程序化修改（切页归零、组件定位、键盘翻页、拖拽等）回推至运行时 `ScrollableArea` 单一事实源。
        if (self.state.content_scroll - prev_content).abs() > 0.01 {
            ctx.scroll_to(
                CONTENT_SCROLL_AREA_ID,
                Vec2::new(0.0, self.state.content_scroll),
            );
        }
        if (self.nav_view.scroll_offset - prev_nav).abs() > 0.01 {
            self.last_rt_nav_scroll = self.nav_view.scroll_offset;
            ctx.scroll_to(
                NAV_SCROLL_AREA_ID,
                Vec2::new(0.0, self.nav_view.scroll_offset),
            );
        }
        for card in 0..LIST_SCROLL_AREA_IDS.len() {
            if (self.state.demo.list_scroll[card] - prev_lists[card]).abs() > 0.01 {
                ctx.scroll_to(
                    LIST_SCROLL_AREA_IDS[card],
                    Vec2::new(0.0, self.state.demo.list_scroll[card]),
                );
            }
        }
        if (self.state.parity_inspector.list_scroll - prev_parity).abs() > 0.01 {
            ctx.scroll_to(
                PARITY_LIST_SCROLL_AREA_ID,
                Vec2::new(0.0, self.state.parity_inspector.list_scroll),
            );
        }
        if (self.state.search.scroll_offset_y - prev_search_scroll).abs() > 0.01 {
            ctx.scroll_to(
                search_box_scroll_node(target::id(Target::Search)),
                Vec2::new(0.0, self.state.search.scroll_offset_y),
            );
        }
        if let Some(scroll_y) = self.take_pending_content_scroll() {
            ctx.set_scroll_offset(CONTENT_SCROLL_AREA_ID, Vec2::new(0.0, scroll_y));
        }
        if self.take_devtools_toggle_request() {
            ctx.request_devtools_toggle();
        }
        if self.state.show_devtools != ctx.devtools_open {
            self.state.show_devtools = ctx.devtools_open;
            self.state.bump();
        }
        // 排空独立旗舰演示窗口启动队列，经 `WindowCommand::OpenWindow` 触发真实新窗。
        for kind in self.take_pending_standalone_launches() {
            ctx.push_window_command(RuntimeWindowCommand::OpenWindow(
                kind.default_window_config(self.state.locale),
            ));
        }
        // 同步顶栏/设置页缩放、三态主题（含高对比度后景挂起）与全局圆角设置回运行时上下文。
        let target_ui_scale = self.state.zoom();
        if (ctx.ui_scale - target_ui_scale).abs() > 1e-4 {
            let _ = ctx.set_ui_scale(target_ui_scale);
        }
        let theme_kind = crate::theme::kind(self.state.theme);
        if ctx.theme != theme_kind {
            ctx.theme = theme_kind;
            crate::pages::settings::sync_effective_backdrop_to_showcase(&mut self.state, ctx);
            self.sync_backdrop_plan();
        }
        let store_corner =
            unbound_settings::store_corner_settings(self.state.settings_controller.store());
        if ctx.corner_settings() != store_corner {
            ctx.set_corner_settings(store_corner);
        }
        let store_tabs = unbound_settings::store_tab_sizing(self.state.settings_controller.store());
        if ctx.tab_sizing() != store_tabs {
            ctx.set_tab_sizing(store_tabs);
        }
        // 同步 3D 视口注册、网格上传、相机、着色参数、渲染缩放与离页注销指令。
        self.sync_custom_viewport_ops(ctx);
        // 仅推进 3D 相机/过渡等非布局动画的 `Tick` 返回 `PAINT`（空闲时返回 `NONE`），避免无谓重排。
        if is_tick_event && !tick_needs_layout {
            if tick_moved || self.state.revision != prev_revision {
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            return EventOutcome::new(DirtyFlags::NONE);
        }
        // 外壳会绘制被请求的每一帧；`view` 根据交互快照决定是否需要重建场景。
        if stop_propagation {
            EventOutcome::stopping(DirtyFlags::LAYOUT)
        } else {
            EventOutcome::new(DirtyFlags::LAYOUT)
        }
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        // 上报展厅自绘标题栏高度，确保右侧停靠的 UI DevTools 抽屉避让右上角窗口控制三键。
        view.set_devtools_top_inset(crate::layout_tree::TOP_BAR_HEIGHT);
        let live_rescue = self.tray_rescue_atomic_count();
        if live_rescue != self.state.tray.rescue_trigger_count {
            self.state.tray.rescue_trigger_count = live_rescue;
            self.state.bump();
        }
        let viewport = (view.ctx.viewport.x, view.ctx.viewport.y);
        let inter = Interaction {
            hovered: view.ctx.hovered,
            pressed: view.ctx.pressed,
            focused: view.ctx.focused,
            focus_visible: view.ctx.focus_visible,
        };
        // 云母纹理在后台生成、解码：先提交/绘制，再用最新可见性决定根背景。
        // 可见性翻转本身必须触发重建，否则不透明底色会一直盖着已经就绪的纹理。
        // 后景计划先于绘制同步：选择变化会在同一帧写入实际生效组合并请求重建。
        self.sync_backdrop_plan();
        let plan = self.state.backdrop_plan.clone();
        // 只有自绘路径才需要生成、同步并绘制壁纸纹理；原生路径与「无后景」跳过，
        // 避免无意义的 CPU 与内存开销。
        let draws_self_drawn =
            plan.material_kind != MaterialKind::None && plan.source == BackdropSource::SelfDrawn;
        self.mica.set_enabled(draws_self_drawn);
        self.mica.set_strength(plan.self_drawn_opacity);
        let was_mica_visible = self.mica.visible();
        let uv_changed = if draws_self_drawn {
            self.mica.sync(plan.texture, plan.uv, view.event_sender())
        } else {
            false
        };
        let mica_visible = self
            .mica
            .draw(view, unbound_app::ui_key!("showcase_mica_backdrop"));
        if mica_visible != was_mica_visible {
            // 纹理就绪会改变计划里的根背景透明性；先刷新计划再重建，避免
            // 用上一帧的结论把刚可见的后景重新盖住。
            self.sync_backdrop_plan();
        }
        // 从运行时 `ScrollableArea` 单一事实源同步最新偏移（涵盖滚轮链、中键自动滚动与轨道跳转）。
        let mut scroll_synced = false;
        let rt_content = view.scroll_offset(CONTENT_SCROLL_AREA_ID).y;
        if (rt_content - self.state.content_scroll).abs() > 0.01 {
            self.state.content_scroll = rt_content;
            scroll_synced = true;
        }
        let rt_nav = view.scroll_offset(NAV_SCROLL_AREA_ID).y;
        if (rt_nav - self.last_rt_nav_scroll).abs() > 0.01 {
            self.last_rt_nav_scroll = rt_nav;
            if (rt_nav - self.nav_view.scroll_offset).abs() > 0.01 {
                self.nav_view.scroll_offset = rt_nav;
                scroll_synced = true;
            }
        }
        for (card, &area_id) in LIST_SCROLL_AREA_IDS.iter().enumerate() {
            let rt_list = view.scroll_offset(area_id).y;
            if (rt_list - self.state.demo.list_scroll[card]).abs() > 0.01 {
                self.state.demo.list_scroll[card] = rt_list;
                scroll_synced = true;
            }
        }
        let rt_parity = view.scroll_offset(PARITY_LIST_SCROLL_AREA_ID).y;
        if (rt_parity - self.state.parity_inspector.list_scroll).abs() > 0.01 {
            self.state.parity_inspector.list_scroll = rt_parity;
            scroll_synced = true;
        }
        let rt_search = view
            .scroll_offset(search_box_scroll_node(target::id(Target::Search)))
            .y;
        if (rt_search - self.state.search.scroll_offset_y).abs() > 0.01 {
            self.state.search.scroll_offset_y = rt_search;
            scroll_synced = true;
        }
        if scroll_synced {
            self.state.bump();
        }
        let surface_ctx = view.collector().surface_context();
        let surface_ctx_changed = self.surface_context != surface_ctx;
        if surface_ctx_changed {
            self.surface_context = surface_ctx;
        }
        if mica_visible != was_mica_visible
            || uv_changed
            || surface_ctx_changed
            || self.needs_rebuild(viewport, &inter, view.ctx.force)
        {
            self.rebuild_with_icon_atlas(viewport, inter, view.icon_atlas_mut());
        }
        let collector = view.collector();
        // 外壳场景自带从 0 起算的载荷 / 变换 / 裁剪索引；收集器里已经压入了
        // 云母背板等图元，必须重定位后再拼接，否则字形的 UV 会整体错位。
        collector.append_scene(
            &self.scene.primitives,
            &self.scene.transforms,
            &self.scene.clips,
            &self.scene.payloads,
        );
        // 将外壳 `Canvas` 解析 `WidgetOutput.surfaces` 产出的背板模糊请求透传至 `SceneCollector`（已应用 `CornerContext`，直接追加避免二次缩放）。
        collector
            .backdrops
            .extend(self.scene.backdrops.iter().cloned());
        // 这些区域是运行时路由器在下一帧进行拾取的依据；外壳从不自行路由。
        // 这里采用拷贝而非移动，以便检查上一帧的调用方仍能看到它们。
        //
        collector.regions.extend_from_slice(&self.regions);
        for emit in &self.focus_emits {
            match emit {
                unbound_widgets::FocusEmit::BeginScope(scope) => {
                    collector.begin_focus_scope(*scope);
                }
                unbound_widgets::FocusEmit::Node(focus_node) => {
                    collector.push_focus_node(*focus_node);
                }
                unbound_widgets::FocusEmit::EndScope => {
                    collector.end_focus_scope();
                }
            }
        }
        collector
            .node_spans
            .extend(self.node_spans().iter().map(|(k, v)| (*k, *v)));
        // 外壳每帧都会从头重建语义树，因此交出一份拷贝可使上一帧保持可检查状态。
        //
        collector.semantics = self.semantics.clone();
        // 将外壳 `Canvas` 产出的文本 Arena 与裁剪 AABB 快照回传至运行时（同帧共存追加，
        // 确保展厅内纯画布文本与声明式控件文本均可右键命中复制）。
        view.set_frame_text_arena(
            self.text_arena.clone(),
            self.text_spans.clone(),
            self.clip_aabbs.clone(),
        );
        // 将本帧全部可滚动区域（主页面、侧边栏、演示列表卡片、检视台列表）注册至运行时底层基础设施。
        for area in self.scroll_areas() {
            view.register_scroll_area(area);
        }
        // 当激活模块化设置页时，先同步最新安装产物快照，再声明式渲染完整设置界面。
        if self.state.active_page == PageId::Settings
            && self.layout.content.size.x > 0.0
            && self.layout.content.size.y > 0.0
        {
            let _ = self.sync_install_artifacts_to_settings();
            crate::pages::settings::render_settings_page(
                view,
                self.layout.content,
                &mut self.state,
            );
        }
        // 当激活路径选择器与全局拖拽引导页时，通过 ViewBuilder 声明式渲染真实 PathPicker 与拖放闭环。
        if self.state.active_page == PageId::PathPicker
            && self.layout.content.size.x > 0.0
            && self.layout.content.size.y > 0.0
        {
            crate::pages::path_picker::render_path_picker_page(
                view,
                self.layout.content,
                &self.state,
            );
        }

        // 挂载领域无关的 `CustomViewport` 容器与 Z 抬升 HUD 覆盖层按钮。
        if self.is_custom_viewport_active()
            && let Some(vp_rect) = self
                .state
                .custom_viewport
                .last_viewport_rect
                .get()
                .filter(|r| r.size.x > 0.0 && r.size.y > 0.0)
        {
            let knobs = self.state.custom_viewport_knobs();
            let interactive = knobs.interactive && !knobs.disabled;
            let mut host_desc = unbound_abi::RawNodeDesc::container()
                .row()
                .gap(8.0)
                .padding(unbound_abi::Edges::all(12.0))
                .width(unbound_abi::Dim::px(vp_rect.size.x))
                .height(unbound_abi::Dim::px(vp_rect.size.y));
            host_desc.position = unbound_abi::Position::Absolute as u8;
            host_desc.inset = unbound_abi::Edges {
                left: vp_rect.origin.x,
                top: vp_rect.origin.y,
                right: 0.0,
                bottom: 0.0,
            };
            let placeholder_tok = if knobs.transparent_bg {
                unbound_theme::Token::NONE
            } else {
                unbound_theme::Token::SURFACE_SUNKEN
            };
            let vp_desc =
                unbound_widgets::CustomViewportDesc::new(self.state.custom_viewport.viewport_id)
                    .with_size(vp_rect.size)
                    .with_opacity(knobs.opacity)
                    .with_render_scale(knobs.render_scale)
                    .with_border(knobs.border_width, unbound_theme::Token::OUTLINE)
                    .with_placeholder_color(placeholder_tok)
                    .with_interactive(interactive)
                    .with_suppress_middle_auto_scroll(true)
                    .with_consume_wheel(true)
                    .with_z(unbound_widgets::CUSTOM_VIEWPORT_DEFAULT_Z.saturating_add(1))
                    .with_alt("Custom GPU offscreen viewport");

            view.custom_viewport_with_overlay(
                unbound_app::ui_key!("showcase_custom_viewport"),
                host_desc,
                vp_desc,
                |ov| {
                    ov.button(
                        unbound_app::ui_key!("showcase_custom_vp_hud_palette"),
                        unbound_widgets::ButtonDesc::new(
                            unbound_math::Rect::new(0.0, 0.0, 124.0, 30.0),
                            "Cycle Palette",
                        ),
                    );
                    ov.button(
                        unbound_app::ui_key!("showcase_custom_vp_hud_step"),
                        unbound_widgets::ButtonDesc::new(
                            unbound_math::Rect::new(0.0, 0.0, 104.0, 30.0),
                            "Step Phase",
                        ),
                    );
                },
            );
        }

        // 将展厅自持的演示资产纹理与字形缓存待上传批次统一汇入 `FrameReport::atlas_uploads`；
        // 图标统一经 `view.icon_atlas_mut()` 光栅化至运行时单一 `IconAtlas`（ADR-0078），由 `AppRuntime::frame` 自动汇聚上传。
        let demo_uploads = self.state.demo.take_asset_uploads();
        let glyph_uploads = self.labels.cache.take_updates().into_iter().map(|update| {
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
        view.push_atlas_uploads(demo_uploads.into_iter().chain(glyph_uploads));
    }

    fn on_app_exit(&mut self, _state: &mut Self::State, _ctx: &mut AppContext) {
        let _ = self.updater.on_exit();
    }
}

impl GalleryApp {
    /// 启动时默认挂载真实托管系统托盘，提交常规与急救菜单并注册零锁急救回调。
    fn mount_default_tray(&mut self, ctx: &mut AppContext) {
        let tray_theme = if crate::theme::is_dark(self.state.theme) {
            TrayThemeMode::Dark
        } else {
            TrayThemeMode::Light
        };
        let config = TrayConfig::new(self.state.tray.tooltip.clone())
            .with_icon(crate::tray::build_showcase_icon_source(
                self.state.tray.icon_mode,
                self.state.tray.status,
            ))
            .with_status(self.state.tray.status)
            .with_visible(self.state.tray.visible)
            .with_menu(crate::tray::build_showcase_tray_menu(&self.state))
            .with_rescue_menu(crate::tray::build_showcase_rescue_menu())
            .with_theme(tray_theme)
            .with_menu_presentation_policy(self.state.tray.menu_presentation_policy)
            .with_custom_menu_timeout_ms(self.state.tray.custom_menu_timeout_ms);

        match ctx.mount_tray(config) {
            Ok(id) => {
                self.state.tray.tray_id = Some(id);
                self.state.tray.mounted = true;
                self.state.tray.menu_revision = 1;
                self.state.tray.backend_name = default_tray_backend_label().to_owned();
                self.state
                    .tray
                    .push_log(format!("Mounted managed tray (id={})", id.raw()));

                let resume_counter = Arc::clone(&self.tray_rescue_counter);
                let resume_flag = Arc::clone(&self.tray_rescue_resume);
                let _ = ctx.tray_register_rescue_callback(
                    id,
                    crate::tray::RESCUE_RESUME_HEARTBEAT,
                    move || {
                        resume_counter.fetch_add(1, Ordering::SeqCst);
                        resume_flag.store(true, Ordering::SeqCst);
                    },
                );

                let exit_counter = Arc::clone(&self.tray_rescue_counter);
                let exit_armed = Arc::clone(&self.tray_rescue_force_exit);
                let _ = ctx.tray_register_rescue_callback(
                    id,
                    crate::tray::RESCUE_FORCE_EXIT,
                    move || {
                        exit_counter.fetch_add(1, Ordering::SeqCst);
                        if exit_armed.load(Ordering::Acquire) {
                            std::process::exit(0);
                        }
                    },
                );
            }
            Err(error) => {
                self.state.tray.mounted = false;
                self.state.tray.backend_name = "unavailable".to_owned();
                self.state
                    .tray
                    .push_log(format!("Tray mount failed: {error}"));
            }
        }

        self.state.tray.supports_custom_menu = ctx.supports_custom_menu();
        self.state.tray.last_presentation_outcome = ctx.last_presentation_outcome();

        let policy = if self.state.tray.close_to_tray {
            WindowClosePolicy::HideToTray
        } else {
            WindowClosePolicy::ExitOnLastWindow
        };
        ctx.set_window_close_policy(policy);
    }

    /// 轮询零锁急救回调写入的原子信号，并在主线程安全回写状态与解除停滞覆写。
    fn poll_tray_rescue_signals(&mut self, ctx: &mut AppContext) -> bool {
        let mut changed = false;
        let count = self.tray_rescue_atomic_count();
        if count != self.state.tray.rescue_trigger_count {
            self.state.tray.rescue_trigger_count = count;
            changed = true;
        }
        if self.tray_rescue_resume.swap(false, Ordering::AcqRel) {
            self.state.tray.heartbeat_stalled = false;
            if let Some(id) = self.state.tray.tray_id {
                let _ = ctx.tray_set_heartbeat_stalled_override(id, None);
            }
            self.state
                .tray
                .push_log("Rescue: Resume Heartbeat executed");
            changed = true;
        }
        let supports_custom = ctx.supports_custom_menu();
        if supports_custom != self.state.tray.supports_custom_menu {
            self.state.tray.supports_custom_menu = supports_custom;
            changed = true;
        }
        let outcome = ctx.last_presentation_outcome();
        if outcome != self.state.tray.last_presentation_outcome {
            self.state.tray.last_presentation_outcome = outcome;
            changed = true;
        }
        if changed {
            self.state.bump();
        }
        changed
    }

    /// 将 [`GalleryState`] 中的托盘属性、声明式菜单、关闭策略与待发通知同步到托管托盘后端。
    pub fn sync_tray(&mut self, ctx: &mut AppContext) {
        let policy = if self.state.tray.close_to_tray {
            WindowClosePolicy::HideToTray
        } else {
            WindowClosePolicy::ExitOnLastWindow
        };
        if ctx.window_close_policy() != policy {
            ctx.set_window_close_policy(policy);
        }

        let theme_kind = crate::theme::kind(self.state.theme);
        if ctx.theme != theme_kind {
            ctx.theme = theme_kind;
            crate::pages::settings::sync_effective_backdrop_to_showcase(&mut self.state, ctx);
            self.sync_backdrop_plan();
        }

        self.state.tray.supports_custom_menu = ctx.supports_custom_menu();
        self.state.tray.last_presentation_outcome = ctx.last_presentation_outcome();

        let Some(tray_id) = self.state.tray.tray_id else {
            self.state.tray.pending_notification = false;
            self.state.tray.pending_hide_window = false;
            return;
        };

        let tray_theme = if crate::theme::is_dark(self.state.theme) {
            TrayThemeMode::Dark
        } else {
            TrayThemeMode::Light
        };
        let _ = ctx.tray_set_tooltip(tray_id, self.state.tray.tooltip.clone());
        let _ = ctx.tray_set_icon(
            tray_id,
            crate::tray::build_showcase_icon_source(
                self.state.tray.icon_mode,
                self.state.tray.status,
            ),
        );
        let _ = ctx.tray_set_status(tray_id, self.state.tray.status);
        let _ = ctx.tray_set_visible(tray_id, self.state.tray.visible);
        let _ = ctx.tray_set_theme(tray_id, tray_theme);
        let _ = ctx.set_menu_presentation_policy(tray_id, self.state.tray.menu_presentation_policy);
        let _ = ctx.set_custom_menu_timeout_ms(tray_id, self.state.tray.custom_menu_timeout_ms);

        let stall_override = if self.state.tray.heartbeat_stalled {
            Some(true)
        } else {
            None
        };
        let _ = ctx.tray_set_heartbeat_stalled_override(tray_id, stall_override);

        if self.state.tray.pending_notification {
            self.state.tray.pending_notification = false;
            let sent = ctx.tray_show_notification(
                tray_id,
                "Unbound UI Showcase",
                "Managed system tray notification test.",
                TrayNotificationSeverity::Info,
            );
            if sent {
                self.state.tray.notification_count =
                    self.state.tray.notification_count.saturating_add(1);
                let count = self.state.tray.notification_count;
                self.state
                    .tray
                    .push_log(format!("Notification #{count} sent"));
            }
        }

        if self.state.tray.pending_hide_window {
            self.state.tray.pending_hide_window = false;
            self.state.tray.window_hidden_to_tray = true;
            ctx.set_window_visible(false);
            self.state.tray.push_log("Console: window hidden to tray");
        }

        if let Some(diff) =
            ctx.tray_set_menu(tray_id, crate::tray::build_showcase_tray_menu(&self.state))
        {
            self.state.tray.menu_revision = diff.revision;
        }
    }

    /// 完整分发托管系统托盘交互与生命周期事件。
    fn handle_tray_event(&mut self, event: TrayEvent, ctx: &mut AppContext) {
        match event {
            TrayEvent::Activated { id } => {
                if self.state.tray.window_hidden_to_tray {
                    self.state.tray.window_hidden_to_tray = false;
                    ctx.set_window_visible(true);
                    ctx.activate_window_foreground();
                    self.state
                        .tray
                        .push_log(format!("Activated (id={}) -> Show Window", id.raw()));
                } else {
                    self.state.tray.window_hidden_to_tray = true;
                    ctx.set_window_visible(false);
                    self.state
                        .tray
                        .push_log(format!("Activated (id={}) -> Hide Window", id.raw()));
                }
                self.state.bump();
            }
            TrayEvent::MenuCommand { id, menu_id } => {
                match menu_id {
                    crate::tray::MENU_TOGGLE_WINDOW => {
                        if self.state.tray.window_hidden_to_tray {
                            self.state.tray.window_hidden_to_tray = false;
                            ctx.set_window_visible(true);
                            ctx.activate_window_foreground();
                            self.state.tray.push_log("Menu: Show Showcase Window");
                        } else {
                            self.state.tray.window_hidden_to_tray = true;
                            ctx.set_window_visible(false);
                            self.state.tray.push_log("Menu: Hide Showcase Window");
                        }
                    }
                    crate::tray::MENU_THEME_LIGHT => {
                        crate::pages::settings::set_showcase_theme_preference(
                            &mut self.state,
                            ThemePreference::Light,
                        );
                        self.state.theme = ThemeKind::Light;
                        ctx.theme = ThemeKind::Light;
                        crate::pages::settings::sync_effective_backdrop_to_showcase(
                            &mut self.state,
                            ctx,
                        );
                        self.sync_backdrop_plan();
                        self.state.tray.push_log("Menu: Theme -> Light");
                    }
                    crate::tray::MENU_THEME_DARK => {
                        crate::pages::settings::set_showcase_theme_preference(
                            &mut self.state,
                            ThemePreference::Dark,
                        );
                        self.state.theme = ThemeKind::Dark;
                        ctx.theme = ThemeKind::Dark;
                        crate::pages::settings::sync_effective_backdrop_to_showcase(
                            &mut self.state,
                            ctx,
                        );
                        self.sync_backdrop_plan();
                        self.state.tray.push_log("Menu: Theme -> Dark");
                    }
                    crate::tray::MENU_NAV_HOME => {
                        self.navigate(PageId::Home);
                        self.state.tray.push_log("Menu: Navigate -> Home");
                    }
                    crate::tray::MENU_NAV_COMPONENTS => {
                        self.navigate(PageId::Components);
                        self.state.tray.push_log("Menu: Navigate -> Components");
                    }
                    crate::tray::MENU_NAV_SYSTEMS => {
                        self.navigate(PageId::Systems);
                        self.state.tray.push_log("Menu: Navigate -> Systems");
                    }
                    crate::tray::MENU_NAV_BACKDROP => {
                        self.navigate(PageId::Backdrop);
                        self.state.tray.push_log("Menu: Navigate -> Backdrop");
                    }
                    crate::tray::MENU_CHECK_NOTIFICATIONS => {
                        self.state.tray.menu_checked_option = !self.state.tray.menu_checked_option;
                        let checked = self.state.tray.menu_checked_option;
                        self.state
                            .tray
                            .push_log(format!("Menu: Notifications Check -> {checked}"));
                    }
                    crate::tray::MENU_DYNAMIC_EXTRA => {
                        self.state
                            .tray
                            .push_log("Menu: Dynamic Diagnostics Item clicked");
                    }
                    crate::tray::MENU_USE_NATIVE_TRAY_MENU => {
                        self.state.tray.toggle_menu_presentation_policy();
                        let policy_label = self.state.tray.menu_presentation_policy_label();
                        self.state
                            .tray
                            .push_log(format!("Menu: Menu Mode -> {policy_label}"));
                    }
                    crate::tray::MENU_SEND_NOTIFICATION => {
                        self.state.tray.pending_notification = true;
                        self.state.tray.push_log("Menu: Send Test Notification");
                    }
                    crate::tray::MENU_TOGGLE_HEARTBEAT_STALL => {
                        self.state.tray.heartbeat_stalled = !self.state.tray.heartbeat_stalled;
                        let stalled = self.state.tray.heartbeat_stalled;
                        self.state
                            .tray
                            .push_log(format!("Menu: Heartbeat Stall -> {stalled}"));
                    }
                    crate::tray::MENU_QUIT => {
                        ctx.exit_app();
                        self.state.tray.push_log("Menu: Quit Showcase");
                    }
                    _ => {
                        self.state.tray.push_log(format!(
                            "MenuCommand (id={}, menu={})",
                            id.raw(),
                            menu_id.raw()
                        ));
                    }
                }
                self.state.bump();
            }
            TrayEvent::SecondaryActivated { id } => {
                self.state
                    .tray
                    .push_log(format!("SecondaryActivated (id={})", id.raw()));
                self.state.bump();
            }
            TrayEvent::DoubleClicked { id } => {
                self.state
                    .tray
                    .push_log(format!("DoubleClicked (id={})", id.raw()));
                self.state.bump();
            }
            TrayEvent::ContextMenuRequested { id } => {
                self.state
                    .tray
                    .push_log(format!("ContextMenuRequested (id={})", id.raw()));
                self.state.bump();
            }
            TrayEvent::Reattached { id } => {
                self.state
                    .tray
                    .push_log(format!("Reattached (id={})", id.raw()));
                self.state.bump();
            }
        }
    }

    /// 执行外壳排队的剪贴板动作。
    fn handle_shell_updater_click(&mut self, node: u64, ctx: &mut AppContext) -> bool {
        if node == target::id(Target::ShellUpdateBadge) {
            self.open_updates_settings();
            return true;
        }
        let banner_root = target::id(Target::ShellUpdateBanner);
        if let Some(action) = unbound_widgets::update_banner_action_for_hit(banner_root, node) {
            let outcome = {
                let (store, view_state, _) = self.state.settings_controller.parts_mut();
                self.updater.handle_banner_action(action, store, view_state)
            };
            match outcome {
                crate::updater::BannerActionOutcome::None => {}
                crate::updater::BannerActionOutcome::Dismissed
                | crate::updater::BannerActionOutcome::RuntimeActionDispatched => {
                    self.state.bump();
                }
                crate::updater::BannerActionOutcome::OpenUpdatesSettings => {
                    self.open_updates_settings();
                }
                crate::updater::BannerActionOutcome::RequestAppExit(_) => {
                    ctx.exit_app();
                }
            }
            return true;
        }
        false
    }

    fn handle_updater_host_action(
        &mut self,
        action: unbound_updater_ui::BridgeHostAction,
        ctx: &mut AppContext,
    ) {
        match action {
            unbound_updater_ui::BridgeHostAction::CopyToClipboard(text) => {
                ctx.clipboard_set(&text);
            }
            unbound_updater_ui::BridgeHostAction::OpenExternalUrl(url) => {
                crate::updater::open_external_url(&url);
            }
            unbound_updater_ui::BridgeHostAction::ExportNetworkProfileFile { suggested_toml } => {
                ctx.clipboard_set(&suggested_toml);
                self.state
                    .settings_controller
                    .view_state_mut()
                    .network_draft
                    .connectivity_status = Some(String::from(
                    "Exported redacted network profile TOML to clipboard",
                ));
                self.state.bump();
            }
            unbound_updater_ui::BridgeHostAction::BrowseLocalPackageFile => {
                self.state
                    .settings_controller
                    .view_state_mut()
                    .updates_runtime
                    .manual_download_expanded = Some(true);
                self.state.bump();
            }
            unbound_updater_ui::BridgeHostAction::ImportNetworkProfileFile => {
                if let Some(raw) = ctx.clipboard_get() {
                    match self.updater.runtime().import_network_profile_str(&raw) {
                        Ok(view) => {
                            let vs = self.state.settings_controller.view_state_mut();
                            vs.network_draft = view;
                            vs.network_draft.connectivity_status =
                                Some(String::from("Imported network profile from clipboard"));
                        }
                        Err(err) => {
                            self.state
                                .settings_controller
                                .view_state_mut()
                                .network_draft
                                .connectivity_status =
                                Some(format!("Failed to import profile from clipboard: {err}"));
                        }
                    }
                    self.state.bump();
                }
            }
            unbound_updater_ui::BridgeHostAction::RequestAppExitAfterHandoff(_) => {
                ctx.exit_app();
            }
        }
    }

    fn drain_clipboard(&mut self, ctx: &mut AppContext) {
        while let Some(request) = self.take_clipboard_request() {
            match request {
                ClipboardRequest::Write(text) => ctx.clipboard_set(&text),
                ClipboardRequest::Read => {
                    if let Some(text) = ctx.clipboard_get() {
                        self.paste_text(&text);
                    }
                }
            }
        }
    }
}

/// 将运行时的按键词汇表转换回外壳已理解的平台按键词汇表。
///
fn platform_key(key: AppKey) -> PlatformKey {
    match key {
        AppKey::Tab => PlatformKey::Named("Tab".into()),
        AppKey::Escape => PlatformKey::Named("Escape".into()),
        AppKey::Enter => PlatformKey::Named("Enter".into()),
        AppKey::Space => PlatformKey::Character(" ".into()),
        AppKey::Backspace => PlatformKey::Named("Backspace".into()),
        AppKey::Delete => PlatformKey::Named("Delete".into()),
        AppKey::Insert => PlatformKey::Named("Insert".into()),
        AppKey::Left => PlatformKey::Named("ArrowLeft".into()),
        AppKey::Right => PlatformKey::Named("ArrowRight".into()),
        AppKey::Up => PlatformKey::Named("ArrowUp".into()),
        AppKey::Down => PlatformKey::Named("ArrowDown".into()),
        AppKey::Home => PlatformKey::Named("Home".into()),
        AppKey::End => PlatformKey::Named("End".into()),
        AppKey::PageUp => PlatformKey::Named("PageUp".into()),
        AppKey::PageDown => PlatformKey::Named("PageDown".into()),
        AppKey::ContextMenu => PlatformKey::Named("ContextMenu".into()),
        AppKey::CapsLock => PlatformKey::Named("CapsLock".into()),
        AppKey::F(number) => PlatformKey::Named(format!("F{number}")),
        AppKey::Copy => PlatformKey::Named("Copy".into()),
        AppKey::Cut => PlatformKey::Named("Cut".into()),
        AppKey::Paste => PlatformKey::Named("Paste".into()),
        AppKey::Undo => PlatformKey::Named("Undo".into()),
        AppKey::Redo => PlatformKey::Named("Redo".into()),
        AppKey::Character(c) => PlatformKey::Character(c.to_string()),
    }
}

fn platform_modifiers(modifiers: AppModifiers) -> Modifiers {
    Modifiers {
        shift: modifiers.shift,
        control: modifiers.ctrl,
        alt: modifiers.alt,
        meta: modifiers.meta,
    }
}

/// 返回当前目标平台的默认托盘后端名称标签（真实宿主与测试启动后可覆盖为精确后端名）。
const fn default_tray_backend_label() -> &'static str {
    #[cfg(windows)]
    {
        "win32"
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        "linux-sni"
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        "noop"
    }
}

#[cfg(test)]
mod focus_navigation_tests {
    use super::*;
    use crate::pages::PageId;
    use crate::shell::{
        NAV_VIEW_NODE, SHOWCASE_CONTENT_LANDMARK_SCOPE, SHOWCASE_TOP_BAR_LANDMARK_SCOPE,
    };
    use crate::target::{self, Target};
    use unbound_app::{AppKey, AppRuntime, Modifiers as AppModifiers};
    use unbound_input::ScopeId;
    use unbound_math::Vec2;
    use unbound_theme::Token;

    #[test]
    fn showcase_sidebar_roving_tab_once_and_f6_landmark_cycle() {
        let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1440.0, 900.0));
        let _ = rt.frame(0.0);

        let top_bar_scope = ScopeId::from_raw(SHOWCASE_TOP_BAR_LANDMARK_SCOPE);
        let nav_scope = ScopeId::from_raw(NAV_VIEW_NODE);
        let content_scope = ScopeId::from_raw(SHOWCASE_CONTENT_LANDMARK_SCOPE);
        let home_nav = target::id(Target::NavPage(PageId::Home.index() as u8));
        let components_nav = target::id(Target::NavPage(PageId::Components.index() as u8));

        // 1. F6 按「标题栏/工具栏 → 侧边栏导航 → 主内容区 → 标题栏/工具栏」顺序确定性循环。
        let _ = rt.key(AppKey::F(6), true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert!(rt.context().is_focus_within(top_bar_scope));

        let _ = rt.key(AppKey::F(6), true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert!(rt.context().is_focus_within(nav_scope));
        assert_eq!(rt.context().focused_raw(), Some(home_nav));

        let _ = rt.key(AppKey::F(6), true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert!(rt.context().is_focus_within(content_scope));

        let _ = rt.key(AppKey::F(6), true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert!(rt.context().is_focus_within(top_bar_scope));

        // 2. Shift+F6 反向循环：标题栏 → 主内容区 → 侧边栏导航。
        let shift = AppModifiers {
            shift: true,
            ..AppModifiers::default()
        };
        let _ = rt.key(AppKey::F(6), true, shift);
        let _ = rt.frame(0.0);
        assert!(rt.context().is_focus_within(content_scope));

        let _ = rt.key(AppKey::F(6), true, shift);
        let _ = rt.frame(0.0);
        assert!(rt.context().is_focus_within(nav_scope));
        assert_eq!(rt.context().focused_raw(), Some(home_nav));

        // 3. 侧边栏内下方向键垂直漫游至 Components，选中态仍为 Home 且双层焦点框与 Accent 竖条独立共存。
        let _ = rt.key(AppKey::Down, true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert_eq!(rt.context().focused_raw(), Some(components_nav));
        assert_eq!(rt.application().state.active_page, PageId::Home);
        assert_eq!(rt.application().nav_view.selected_item_id, Some(home_nav));
        assert_eq!(
            rt.application().nav_view.focused_item_id,
            Some(components_nav)
        );
        assert!(
            rt.application()
                .scene
                .primitives
                .iter()
                .any(|p| p.border_token_or_tex == u32::from(Token::FOCUS_RING_INNER.raw())),
            "focused sidebar item must emit inner focus adorner layer"
        );
        assert!(
            rt.application()
                .scene
                .primitives
                .iter()
                .any(|p| p.border_token_or_tex == u32::from(Token::FOCUS_RING.raw())),
            "focused sidebar item must emit outer focus adorner layer"
        );
        assert!(
            rt.application()
                .scene
                .primitives
                .iter()
                .any(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw())
                    && (p.size[0] - 3.0).abs() < 0.5),
            "selected sidebar item must keep Accent vertical indicator bar"
        );

        // 4. Enter 激活漫游聚焦项，切换当前页至 Components。
        let _ = rt.key(AppKey::Enter, true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert_eq!(rt.application().state.active_page, PageId::Components);

        // 5. Tab 单停点折叠（TabNavigationMode::Once）：一次 Tab 即离开侧边栏进入主内容区。
        let _ = rt.key(AppKey::Tab, true, AppModifiers::default());
        let _ = rt.frame(0.0);
        assert!(
            rt.context().focused_raw().is_some(),
            "Tab from showcase sidebar must advance to next landmark"
        );
        assert!(
            !rt.context().is_focus_within(nav_scope),
            "TabNavigationMode::Once must exit showcase sidebar in a single Tab press"
        );
    }

    #[test]
    fn showcase_reports_frame_text_arena_and_hits_canvas_text() {
        let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1440.0, 900.0));
        let _ = rt.frame(0.0);

        let arena = rt.last_frame_text_arena();
        assert!(
            !arena.text.is_empty(),
            "showcase must forward Canvas text_arena to AppRuntime::last_frame_text_arena"
        );
        assert!(
            !arena.spans.is_empty(),
            "showcase must forward Canvas text_spans to AppRuntime::last_frame_text_arena"
        );
        let first_span = arena
            .spans
            .first()
            .copied()
            .unwrap_or(unbound_app::TextHitSpan {
                rect: unbound_math::Rect::ZERO,
                clip_idx: u32::MAX,
                z: 0,
                start: 0,
                end: 0,
            });
        let hit = arena.hit_test(first_span.rect.center());
        assert!(
            hit.is_some_and(|s| !s.is_empty()),
            "hit_test at a reported span center must return non-empty text"
        );
    }

    #[test]
    fn showcase_syncs_devtools_policy_on_init_and_settings_event() {
        let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1440.0, 900.0));
        let _ = rt.frame(0.0);
        // 默认策略应与 ADR-0074 §1 及 DevToolsAccessPolicy::AlwaysEnabled 一致。
        assert_eq!(
            rt.context().devtools_policy,
            unbound_settings::DevToolsPolicy::Enabled
        );

        // AppRuntime 不暴露 parts_mut()，在独立 GalleryApp 状态与 AppContext 上验证设置事件同步。
        let mut app = GalleryApp::new();
        let mut ctx = AppContext::new(Vec2::new(1440.0, 900.0));
        app.state.show_devtools = true;
        crate::pages::settings::apply_settings_event_to_showcase(
            &mut app.state,
            &unbound_settings::SettingsEvent::DevToolsPolicyChanged(
                unbound_settings::DevToolsPolicy::HotkeyOnly,
            ),
            &mut ctx,
        );
        assert_eq!(
            ctx.devtools_policy,
            unbound_settings::DevToolsPolicy::HotkeyOnly
        );

        crate::pages::settings::apply_settings_event_to_showcase(
            &mut app.state,
            &unbound_settings::SettingsEvent::DevToolsPolicyChanged(
                unbound_settings::DevToolsPolicy::Disabled,
            ),
            &mut ctx,
        );
        assert_eq!(
            ctx.devtools_policy,
            unbound_settings::DevToolsPolicy::Disabled
        );
        assert!(!app.state.show_devtools);
    }
}
