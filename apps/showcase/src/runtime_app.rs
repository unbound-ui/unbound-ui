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
use unbound_icons::IconAtlasFormat;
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
use crate::state::ThemeMode;
use crate::target::{self, Target};
use unbound_widgets::search_box_scroll_node;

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

    /// 便捷切换至 `Viewport3D` 组件详情页（供无头截图与离屏渲染测试使用）。
    pub fn open_viewport_3d_page(&mut self) {
        self.state
            .navigate_to_component(unbound_widgets::WidgetCatalogId::Viewport3D);
    }

    /// 便捷设置 `Viewport3D` 组件详情页的指定旋钮值（供无头截图与离屏渲染测试使用）。
    pub fn set_viewport_3d_knob(&mut self, knob_index: usize, value: f32) {
        let card = crate::pages::components::component_card_index(
            unbound_widgets::WidgetCatalogId::Viewport3D,
        );
        self.state
            .set_knob(PageId::Components, card, knob_index, value);
    }

    /// Syncs the authoritative `Viewport3DState` and knob deltas to `AppContext`.
    pub fn sync_viewport_3d_ops(&mut self, ctx: &mut AppContext) {
        let vp_id = self.state.viewport_3d.state.viewport_id;
        if !self.is_viewport_3d_active() {
            if self.state.viewport_3d.registered {
                ctx.unregister_mesh_viewport(vp_id);
                self.state.viewport_3d.reset_gpu_sync();
            }
            return;
        }

        let knobs = self.state.viewport_3d_knobs();
        let prev_knobs = self.state.viewport_3d.last_applied_knobs;
        let vp_state = &mut self.state.viewport_3d.state;

        if prev_knobs.is_none_or(|p| p.shading_mode != knobs.shading_mode) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetShadingMode(
                knobs.shading_mode,
            ));
        }
        if prev_knobs.is_none_or(|p| p.projection != knobs.projection) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetProjection(
                knobs.projection,
            ));
        }
        if prev_knobs.is_none_or(|p| p.show_grid != knobs.show_grid) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetShowGrid(
                knobs.show_grid,
            ));
        }
        if prev_knobs.is_none_or(|p| p.show_aabb != knobs.show_aabb) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetShowAabb(
                knobs.show_aabb,
            ));
        }
        if prev_knobs.is_none_or(|p| p.auto_rotate != knobs.auto_rotate) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetTurntable(
                knobs.auto_rotate,
            ));
        }
        if prev_knobs.is_none_or(|p| {
            p.nav_preset != knobs.nav_preset
                || p.invert_y != knobs.invert_y
                || (p.render_scale - knobs.render_scale).abs() > 1e-4
        }) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetNavigationConfig(
                knobs.navigation_config(),
            ));
        }
        if prev_knobs.is_none_or(|p| p.up_axis != knobs.up_axis) {
            let _ =
                vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetUpAxis(knobs.up_axis));
        }
        if prev_knobs.is_none_or(|p| (p.roughness - knobs.roughness).abs() > 1e-4) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetRoughness(
                knobs.roughness,
            ));
        }
        if prev_knobs.is_none_or(|p| (p.metallic - knobs.metallic).abs() > 1e-4) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetMetallic(
                knobs.metallic,
            ));
        }
        if prev_knobs.is_none_or(|p| (p.wireframe_opacity - knobs.wireframe_opacity).abs() > 1e-4) {
            let _ = vp_state.apply_event(&unbound_widgets::Viewport3DEvent::SetWireframeOpacity(
                knobs.wireframe_opacity,
            ));
        }

        let tex_changed = prev_knobs.is_none_or(|p| p.surface_texture != knobs.surface_texture);
        let tex_needs_resolve = knobs.surface_texture
            != crate::state::ShowcaseSurfaceTextureMode::None
            && vp_state.surface_texture == unbound_app::MeshSurfaceTexture::None;
        if tex_changed || tex_needs_resolve {
            let surface_tex = match knobs.surface_texture {
                crate::state::ShowcaseSurfaceTextureMode::None => {
                    unbound_app::MeshSurfaceTexture::None
                }
                crate::state::ShowcaseSurfaceTextureMode::Albedo => {
                    self.state.viewport_3d.albedo_texture.map_or(
                        unbound_app::MeshSurfaceTexture::None,
                        unbound_app::MeshSurfaceTexture::Albedo,
                    )
                }
                crate::state::ShowcaseSurfaceTextureMode::MatCap => {
                    self.state.viewport_3d.matcap_texture.map_or(
                        unbound_app::MeshSurfaceTexture::None,
                        unbound_app::MeshSurfaceTexture::MatCap,
                    )
                }
            };
            vp_state.set_surface_texture(surface_tex);
        }
        self.state.viewport_3d.last_applied_knobs = Some(knobs);

        let is_dark = self.state.theme.is_dark();
        let desired_config = (knobs.msaa, knobs.transparent_bg, is_dark);

        if !self.state.viewport_3d.registered
            || self.state.viewport_3d.registered_config != Some(desired_config)
        {
            let vp_state = &self.state.viewport_3d.state;
            let mut pass_desc = unbound_gpu::ViewportRenderPassDesc::new(vp_id);
            pass_desc.sample_count = knobs.msaa;
            pass_desc.clear_color = if knobs.transparent_bg {
                [0.0, 0.0, 0.0, 0.0]
            } else if is_dark {
                [0.09, 0.11, 0.15, 1.0]
            } else {
                [0.91, 0.93, 0.96, 1.0]
            };
            pass_desc.render_scale = vp_state.active_render_scale;
            pass_desc.bounds = self
                .state
                .viewport_3d
                .last_viewport_rect
                .get()
                .unwrap_or_else(|| unbound_math::Rect::new(0.0, 0.0, 640.0, 340.0));
            pass_desc.camera = vp_state.camera;
            pass_desc.show_grid = vp_state.params.show_grid;

            ctx.register_mesh_viewport(vp_id, pass_desc, vp_state.params);
            self.state.viewport_3d.registered = true;
            self.state.viewport_3d.registered_config = Some(desired_config);
            self.state.viewport_3d.uploaded_mesh = None;
        }

        if self.state.viewport_3d.uploaded_mesh != Some(knobs.mesh_preset) {
            let mesh = crate::mesh_presets::build_preset_mesh(knobs.mesh_preset);
            let bounds = unbound_gpu::compute_mesh_aabb(&mesh.vertices);
            let stats = (mesh.vertices.len() as u32, (mesh.indices.len() / 3) as u32);
            let had_mesh = self.state.viewport_3d.uploaded_mesh.is_some();
            self.state.viewport_3d.mesh_stats = stats;
            self.state.viewport_3d.state.set_bounds(Some(bounds));
            if had_mesh {
                let _ = self
                    .state
                    .viewport_3d
                    .state
                    .apply_event(&unbound_widgets::Viewport3DEvent::FocusBounds);
            }
            ctx.upload_viewport_mesh(vp_id, mesh.vertices, Some(mesh.indices));
            self.state.viewport_3d.uploaded_mesh = Some(knobs.mesh_preset);
        }

        self.state.viewport_3d.state.sync_to_context(ctx);
    }

    fn viewport_3d_inspector_bases(&self) -> (u64, u64) {
        let card = crate::pages::components::component_card_index(
            unbound_widgets::WidgetCatalogId::Viewport3D,
        ) as u8;
        let page = PageId::Components.index() as u8;
        let cam_base = target::id(target::Target::Demo(
            page,
            card,
            crate::pages::components::canvas_graph_and_devtools::VP3D_CAM_INSPECTOR_BASE,
        ));
        let light_base = target::id(target::Target::Demo(
            page,
            card,
            crate::pages::components::canvas_graph_and_devtools::VP3D_LIGHT_PAD_BASE,
        ));
        (cam_base, light_base)
    }

    fn current_light_pad_desc(&self) -> unbound_widgets::LightDirectionPad3DDesc<'static> {
        let mut desc = unbound_widgets::LightDirectionPad3DDesc::from_params(
            &self.state.viewport_3d.state.params,
        )
        .with_pad_size(104.0);
        if let Some(slot) = self.state.viewport_3d.albedo_slot {
            desc = desc.with_albedo_slot(slot);
        }
        if let Some(slot) = self.state.viewport_3d.matcap_slot {
            desc = desc.with_matcap_slot(slot);
        }
        desc
    }

    fn handle_viewport_3d_inspector_pointer_down(
        &mut self,
        pos: Vec2,
        target: Option<u64>,
        ctx: &mut AppContext,
    ) -> bool {
        if !self.is_viewport_3d_active() {
            return false;
        }
        let knobs = self.state.viewport_3d_knobs();
        if !knobs.interactive || knobs.disabled {
            return false;
        }
        let Some(hit_node) = target else {
            return false;
        };
        let (cam_base, light_base) = self.viewport_3d_inspector_bases();
        let vp_id = self.state.viewport_3d.state.viewport_id;

        if let Some(part) = unbound_widgets::CameraInspectorPart::from_hit_node(cam_base, hit_node)
            && part.is_slider_track()
            && let Some(cam_rect) = self.state.viewport_3d.camera_inspector_rect.get()
        {
            self.state.viewport_3d.camera_inspector_active = Some(part);
            if let Some(ev) = unbound_widgets::camera_inspector_drag_event(
                part,
                pos,
                cam_rect,
                &self.state.viewport_3d.state.camera,
            ) {
                let _ = self.state.viewport_3d.state.managed_update(
                    &AppEvent::Viewport3D {
                        id: vp_id,
                        event: ev,
                    },
                    ctx,
                );
                self.state.bump();
            }
            return true;
        }

        if let Some(part) =
            unbound_widgets::LightDirectionPadPart::from_hit_node(light_base, hit_node)
            && matches!(
                part,
                unbound_widgets::LightDirectionPadPart::HemispherePad
                    | unbound_widgets::LightDirectionPadPart::RoughnessTrack
                    | unbound_widgets::LightDirectionPadPart::MetallicTrack
                    | unbound_widgets::LightDirectionPadPart::WireframeOpacityTrack
            )
            && let Some(light_rect) = self.state.viewport_3d.light_pad_rect.get()
        {
            self.state.viewport_3d.light_pad_active = Some(part);
            let light_desc = self.current_light_pad_desc();
            if let Some(ev) =
                unbound_widgets::light_pad_event_for_part(part, pos, light_rect, &light_desc)
            {
                let _ = self.state.viewport_3d.state.managed_update(
                    &AppEvent::Viewport3D {
                        id: vp_id,
                        event: ev,
                    },
                    ctx,
                );
                self.state.bump();
            }
            return true;
        }
        false
    }

    fn handle_viewport_3d_inspector_pointer_move(
        &mut self,
        pos: Vec2,
        hovered: Option<u64>,
        ctx: &mut AppContext,
    ) {
        if !self.is_viewport_3d_active() {
            return;
        }
        let (cam_base, light_base) = self.viewport_3d_inspector_bases();
        let next_cam_hover =
            hovered.and_then(|h| unbound_widgets::CameraInspectorPart::from_hit_node(cam_base, h));
        if next_cam_hover != self.state.viewport_3d.camera_inspector_hovered {
            self.state.viewport_3d.camera_inspector_hovered = next_cam_hover;
            self.state.bump();
        }
        let next_light_hover = hovered
            .and_then(|h| unbound_widgets::LightDirectionPadPart::from_hit_node(light_base, h));
        if next_light_hover != self.state.viewport_3d.light_pad_hovered {
            self.state.viewport_3d.light_pad_hovered = next_light_hover;
            self.state.bump();
        }

        let vp_id = self.state.viewport_3d.state.viewport_id;
        if let Some(part) = self.state.viewport_3d.camera_inspector_active
            && let Some(cam_rect) = self.state.viewport_3d.camera_inspector_rect.get()
            && let Some(ev) = unbound_widgets::camera_inspector_drag_event(
                part,
                pos,
                cam_rect,
                &self.state.viewport_3d.state.camera,
            )
        {
            let _ = self.state.viewport_3d.state.managed_update(
                &AppEvent::Viewport3D {
                    id: vp_id,
                    event: ev,
                },
                ctx,
            );
            self.state.bump();
        }
        if let Some(part) = self.state.viewport_3d.light_pad_active
            && let Some(light_rect) = self.state.viewport_3d.light_pad_rect.get()
        {
            let light_desc = self.current_light_pad_desc();
            if let Some(ev) =
                unbound_widgets::light_pad_event_for_part(part, pos, light_rect, &light_desc)
            {
                let _ = self.state.viewport_3d.state.managed_update(
                    &AppEvent::Viewport3D {
                        id: vp_id,
                        event: ev,
                    },
                    ctx,
                );
                self.state.bump();
            }
        }
    }

    fn handle_viewport_3d_inspector_click(
        &mut self,
        node: u64,
        pos: Vec2,
        ctx: &mut AppContext,
    ) -> bool {
        if !self.is_viewport_3d_active() {
            return false;
        }
        let knobs = self.state.viewport_3d_knobs();
        if !knobs.interactive || knobs.disabled {
            return false;
        }
        let (cam_base, light_base) = self.viewport_3d_inspector_bases();
        let vp_id = self.state.viewport_3d.state.viewport_id;
        if let Some(cam_rect) = self.state.viewport_3d.camera_inspector_rect.get()
            && let Some(ev) = unbound_widgets::camera_inspector_event_for_hit(
                cam_base,
                node,
                pos,
                cam_rect,
                &self.state.viewport_3d.state.camera,
            )
        {
            let _ = self.state.viewport_3d.state.managed_update(
                &AppEvent::Viewport3D {
                    id: vp_id,
                    event: ev,
                },
                ctx,
            );
            self.state.bump();
            return true;
        }
        if let Some(light_rect) = self.state.viewport_3d.light_pad_rect.get() {
            let light_desc = self.current_light_pad_desc();
            if let Some(ev) = unbound_widgets::light_pad_event_for_interaction(
                light_base,
                node,
                pos,
                light_rect,
                &light_desc,
            ) {
                let _ = self.state.viewport_3d.state.managed_update(
                    &AppEvent::Viewport3D {
                        id: vp_id,
                        event: ev,
                    },
                    ctx,
                );
                self.state.bump();
                return true;
            }
        }
        false
    }
}

impl Application for GalleryApp {
    type State = ();

    fn init(&mut self, ctx: &mut AppContext) -> Self::State {
        // 初始化即解析默认后景计划，后续每帧再跟随选择变化。
        self.sync_backdrop_plan();
        ctx.theme = crate::theme::kind(self.state.theme == ThemeMode::Dark);
        ctx.set_locale_enum(self.state.locale);
        self.mount_default_tray(ctx);
        let _ = self.updater.on_startup(&mut self.state.settings_state);
        // 若启动时即停留在 `Viewport3D` 组件页（例如 `--shot` 或 L3 离屏测试），
        // 在初始化阶段同步入队 `Register + UploadMesh`，确保首帧即完成离屏 3D 渲染。
        self.sync_viewport_3d_ops(ctx);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        self.set_effective_scale(ctx.effective_scale());
        self.shift_held = ctx.modifiers.shift;
        let prev_revision = self.state.revision;
        let mut is_tick_event = false;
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
                self.handle_viewport_3d_inspector_pointer_move(pos, ctx.hovered, ctx);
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
                    && self.handle_viewport_3d_inspector_pointer_down(pos, target, ctx)
                {
                } else if button != PointerButton::Middle {
                    self.pointer_down(pos, target, button);
                }
            }
            AppEvent::PointerUp { pos, .. } => self.pointer_up(pos),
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
                    ) {
                        crate::pages::settings::SettingsClickOutcome::Handled => {
                            self.sync_backdrop_plan();
                        }
                        crate::pages::settings::SettingsClickOutcome::HostAction(action) => {
                            self.sync_backdrop_plan();
                            self.handle_updater_host_action(action, ctx);
                        }
                        crate::pages::settings::SettingsClickOutcome::NotHandled => {
                            if !self.handle_viewport_3d_inspector_click(node, pos, ctx) {
                                self.click(node, pos);
                            }
                        }
                    }
                } else if self.handle_viewport_3d_inspector_click(node, pos, ctx) {
                } else {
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
            AppEvent::DragStart { pos, .. } | AppEvent::Drag { pos, .. } => {
                self.pointer_move(pos);
                self.handle_viewport_3d_inspector_pointer_move(pos, ctx.hovered, ctx);
            }
            AppEvent::DoubleClick { node, pos } => {
                if node == 0 && pos.y < crate::layout_tree::TOP_BAR_HEIGHT {
                    ctx.push_window_command(RuntimeWindowCommand::ToggleMaximize);
                } else if let Some(target) = target::decode(node) {
                    self.double_click_editor(target, pos);
                }
            }
            AppEvent::ContextMenu { node, pos } => {
                // 3D 视口内右键用于平移（Pan）手势，绝不弹出文本编辑器上下文菜单。
                if !self.is_viewport_3d_hit(pos)
                    && let Some(target) = target::decode(node)
                {
                    let clipboard_has_text = ctx.clipboard_get().is_some();
                    self.open_editor_menu(target, pos, clipboard_has_text);
                }
            }
            AppEvent::Shortcut { .. } => {
                // 外壳尚未注册按键映射绑定；运行时会为已注册的应用解析快捷键。
                //
            }
            AppEvent::Wheel { pos, delta, .. } => {
                let menu_was_open = self.editor_menu_open();
                self.pointer_move(pos);
                if !menu_was_open && self.is_viewport_3d_hit(pos) {
                    // Runtime routes Viewport3D wheel zoom via AppEvent::Viewport3D; block outer page scroll.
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
                if pressed {
                    if modifiers.ctrl && matches!(key, AppKey::Character('n' | 'N')) {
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
                self.state.theme = if kind == ThemeKind::Dark {
                    ThemeMode::Dark
                } else {
                    ThemeMode::Light
                };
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
                let vp_moved = self.is_viewport_3d_active()
                    && self
                        .state
                        .viewport_3d
                        .state
                        .managed_update(&AppEvent::Tick { dt }, ctx);
                if vp_moved {
                    self.state.bump();
                }
                let updater_changed = self
                    .updater
                    .sync_to_settings(&mut self.state.settings_state);
                let badge_animating = matches!(
                    self.updater.active_badge_state(self.updater_badge_phase),
                    unbound_widgets::UpdateStatusBadgeState::Downloading { .. }
                );
                if badge_animating {
                    self.updater_badge_phase =
                        (self.updater_badge_phase + dt * 0.85).rem_euclid(1.0);
                }
                if updater_changed {
                    self.state.bump();
                }
                tick_moved = moved || vp_moved || updater_changed || badge_animating;
                tick_needs_layout = needs_layout;
            }
            AppEvent::UiScaleChanged { scale } => {
                // 缩放档位由 AppContext 统一吸附并激活 OSD 提示，随后强制重建场景。
                ctx.set_ui_scale(scale);
                self.state.bump();
            }
            AppEvent::LocaleChanged { locale } => {
                let parsed = Locale::from_tag(&locale);
                self.state.set_locale(parsed);
                ctx.set_locale_enum(parsed);
            }
            // 云母纹理已生成：下一帧 `view` 会把它提交给资产中心并绘制。
            AppEvent::Custom { id, .. } if unbound_app::is_mica_ready_event(id) => {
                self.state.bump();
            }
            AppEvent::Timer { token } => {
                let _ = self.handle_tooltip_timer(token);
            }
            AppEvent::Viewport3D {
                id,
                event: vp_event,
            } => {
                if self.is_viewport_3d_active()
                    && id == self.state.viewport_3d.state.viewport_id
                    && self.state.viewport_3d.state.managed_update(
                        &AppEvent::Viewport3D {
                            id,
                            event: vp_event,
                        },
                        ctx,
                    )
                {
                    self.state.bump();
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
            | AppEvent::OverlayDismissed { .. }
            | AppEvent::ContextMenuAction { .. }
            | AppEvent::ContextMenuSliderChanged { .. }
            | AppEvent::ContextMenuQuickAction { .. }
            | AppEvent::ContextMenuSubmenuOpening { .. }
            | AppEvent::NodePointerEnter { .. }
            | AppEvent::NodePointerMove { .. }
            | AppEvent::NodePointerLeave { .. }
            | AppEvent::DragEnd { .. }
            | AppEvent::Moved { .. }
            | AppEvent::CloseRequested
            | AppEvent::Occluded(_)
            | AppEvent::WindowOccluded(_)
            | AppEvent::WindowMinimized(_)
            | AppEvent::WindowVisibilityChanged(_)
            | AppEvent::WindowFocused(true)
            | AppEvent::SystemAccentChanged { .. }
            | AppEvent::SystemTransparencyChanged { .. }
            | AppEvent::SystemWallpaperChanged
            | AppEvent::DisplayTopologyChanged
            | AppEvent::MonitorChanged { .. }
            | AppEvent::VirtualDesktopChanged
            | AppEvent::ModifiersChanged { .. }
            | AppEvent::Custom { .. }
            | AppEvent::Command { .. } => {}
            AppEvent::PointerCancel { .. } | AppEvent::WindowFocused(false) => {
                self.cancel_interactions();
            }
            AppEvent::Tray(tray_event) => {
                self.handle_tray_event(tray_event, ctx);
            }
        }

        // 当处于模块化设置页时，同步设置视图内搜索框与 Hex 颜色输入框的实时缓冲文本。
        if self.state.active_page == PageId::Settings {
            let _ = crate::pages::settings::sync_settings_text_inputs(ctx, &mut self.state);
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
        // 同步主题、语言与全局圆角设置回运行时上下文。
        let theme_kind = crate::theme::kind(self.state.theme.is_dark());
        if ctx.theme != theme_kind {
            ctx.theme = theme_kind;
        }
        if ctx.corner_settings() != self.state.settings_state.appearance.corner {
            ctx.set_corner_settings(self.state.settings_state.appearance.corner);
        }
        // 同步 3D 视口注册、网格上传、相机、着色参数、渲染缩放与离页注销指令。
        self.sync_viewport_3d_ops(ctx);
        // 仅推进 3D 相机/过渡等非布局动画的 `Tick` 返回 `PAINT`（空闲时返回 `NONE`），避免无谓重排。
        if is_tick_event && !tick_needs_layout {
            if tick_moved || self.state.revision != prev_revision {
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            return EventOutcome::new(DirtyFlags::NONE);
        }
        // 外壳会绘制被请求的每一帧；`view` 根据交互快照决定是否需要重建场景。
        EventOutcome::new(DirtyFlags::LAYOUT)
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
        if mica_visible != was_mica_visible
            || uv_changed
            || self.needs_rebuild(viewport, &inter, view.ctx.force)
        {
            self.rebuild(viewport, inter);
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
        // 将本帧全部可滚动区域（主页面、侧边栏、演示列表卡片、检视台列表）注册至运行时底层基础设施。
        for area in self.scroll_areas() {
            view.register_scroll_area(area);
        }
        // 当激活模块化设置页时，在主内容视口内通过 `ViewBuilder::settings_system` 声明式渲染完整设置界面。
        if self.state.active_page == PageId::Settings
            && self.layout.content.size.x > 0.0
            && self.layout.content.size.y > 0.0
        {
            crate::pages::settings::render_settings_page(
                view,
                self.layout.content,
                &mut self.state,
            );
        }

        // Mount the unified Viewport3D with built-in HUDs (Gizmo, Toolbar, StatsOverlay, ScaleBar).
        if self.is_viewport_3d_active() {
            if self.state.viewport_3d.albedo_texture.is_none() {
                let albedo = view.upload_external_rgba8_with_sampler(
                    128,
                    128,
                    true,
                    unbound_gpu::ExternalTextureFilter::Linear,
                    unbound_gpu::TextureAddressMode::Repeat,
                    crate::mesh_presets::build_sample_albedo_rgba8(128),
                );
                self.state.viewport_3d.albedo_texture = Some(albedo);
            }
            if self.state.viewport_3d.matcap_texture.is_none() {
                let matcap = view.upload_external_rgba8(
                    128,
                    128,
                    true,
                    crate::mesh_presets::build_sample_matcap_rgba8(128),
                );
                self.state.viewport_3d.matcap_texture = Some(matcap);
            }
            self.state.viewport_3d.albedo_slot = self
                .state
                .viewport_3d
                .albedo_texture
                .and_then(|h| view.assets().external_texture_slot(h).map(|(s, _, _)| s));
            self.state.viewport_3d.matcap_slot = self
                .state
                .viewport_3d
                .matcap_texture
                .and_then(|h| view.assets().external_texture_slot(h).map(|(s, _, _)| s));
        }

        if self.is_viewport_3d_active()
            && let Some(vp_rect) = self
                .state
                .viewport_3d
                .last_viewport_rect
                .get()
                .filter(|r| r.size.x > 0.0 && r.size.y > 0.0)
        {
            let knobs = self.state.viewport_3d_knobs();
            let vp_state = &self.state.viewport_3d.state;
            let interactive = knobs.interactive && !knobs.disabled;
            let mut host_desc = unbound_abi::RawNodeDesc::container()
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
            let (verts, tris) = self.state.viewport_3d.mesh_stats;
            let bounds_size = vp_state.bounds.map_or([0.0, 0.0, 0.0], |(min, max)| {
                [
                    (max[0] - min[0]).abs(),
                    (max[1] - min[1]).abs(),
                    (max[2] - min[2]).abs(),
                ]
            });
            let stats = unbound_widgets::Viewport3DStatsData::default()
                .with_counts(verts, tris)
                .with_bounds_size(bounds_size)
                .with_render_scale(vp_state.active_render_scale)
                .with_projection(vp_state.camera.projection);
            let gizmo = unbound_widgets::OrientationGizmo3DDesc::new(vp_state.camera)
                .with_corner(unbound_widgets::GizmoCorner::TopRight)
                .with_size(84.0)
                .with_margin(12.0)
                .with_interactive(interactive);
            let toolbar = unbound_widgets::Viewport3DToolbarDesc::new()
                .with_shading_mode(vp_state.params.shading_mode)
                .with_projection(vp_state.camera.projection)
                .with_show_grid(vp_state.params.show_grid)
                .with_show_aabb(vp_state.params.show_aabb)
                .with_turntable_enabled(vp_state.turntable_enabled)
                .with_anchor(unbound_widgets::Viewport3DHudAnchor::TopLeft)
                .with_interactive(interactive);
            let stats_overlay = unbound_widgets::Viewport3DStatsOverlayDesc::new(stats)
                .with_anchor(unbound_widgets::Viewport3DHudAnchor::BottomLeft)
                .with_interactive(interactive);
            let scale_bar = unbound_widgets::Viewport3DScaleBarDesc::new(vp_state.camera)
                .with_anchor(unbound_widgets::Viewport3DHudAnchor::BottomRight);

            let vp_desc = unbound_widgets::viewport_3d::Viewport3DDesc::new(vp_state.viewport_id)
                .with_size(vp_rect.size)
                .with_opacity(knobs.opacity)
                .with_render_scale(vp_state.active_render_scale)
                .with_border(knobs.border_width, unbound_theme::Token::OUTLINE)
                .with_placeholder_color(placeholder_tok)
                .with_interactive(interactive)
                .with_z(unbound_widgets::viewport_3d::VIEWPORT_3D_DEFAULT_Z.saturating_add(1))
                .with_gizmo_desc(gizmo)
                .with_toolbar(toolbar)
                .with_stats_overlay(stats_overlay)
                .with_scale_bar(scale_bar)
                .with_alt("Interactive 3D mesh viewport");
            let _ = view.viewport_3d_with_layout(
                unbound_app::ui_key!("showcase_viewport_3d"),
                host_desc,
                vp_desc,
            );
        }

        // 将展厅自持的演示资产纹理、字形缓存与图标图集待上传批次统一汇入 `FrameReport::atlas_uploads`，
        // 由 `MultiWindowCoordinator` 自动分窗口提交至共享设备上的对应 `AtlasSet`。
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
        let icon_uploads = self
            .labels
            .icon_atlas
            .take_pending_uploads()
            .into_iter()
            .map(|upload| AtlasUpload {
                kind: match upload.format {
                    IconAtlasFormat::R8 => AtlasKind::R8,
                    IconAtlasFormat::Rgba8 => AtlasKind::Rgba8,
                },
                layer: upload.layer,
                x: upload.x,
                y: upload.y,
                width: upload.width,
                height: upload.height,
                data: upload.data,
            });
        view.push_atlas_uploads(
            demo_uploads
                .into_iter()
                .chain(glyph_uploads)
                .chain(icon_uploads),
        );
    }
}

impl GalleryApp {
    /// 启动时默认挂载真实托管系统托盘，提交常规与急救菜单并注册零锁急救回调。
    fn mount_default_tray(&mut self, ctx: &mut AppContext) {
        let tray_theme = if self.state.theme.is_dark() {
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

        let theme_kind = crate::theme::kind(self.state.theme.is_dark());
        if ctx.theme != theme_kind {
            ctx.theme = theme_kind;
        }

        self.state.tray.supports_custom_menu = ctx.supports_custom_menu();
        self.state.tray.last_presentation_outcome = ctx.last_presentation_outcome();

        let Some(tray_id) = self.state.tray.tray_id else {
            self.state.tray.pending_notification = false;
            self.state.tray.pending_hide_window = false;
            return;
        };

        let tray_theme = if self.state.theme.is_dark() {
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
                        self.state.settings_state.appearance.theme = ThemePreference::Light;
                        self.state.theme = ThemeMode::Light;
                        ctx.theme = ThemeKind::Light;
                        self.state.tray.push_log("Menu: Theme -> Light");
                    }
                    crate::tray::MENU_THEME_DARK => {
                        self.state.settings_state.appearance.theme = ThemePreference::Dark;
                        self.state.theme = ThemeMode::Dark;
                        ctx.theme = ThemeKind::Dark;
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
                        ctx.push_window_command(RuntimeWindowCommand::Close);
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
            match self
                .updater
                .handle_banner_action(action, &mut self.state.settings_state)
            {
                crate::updater::BannerActionOutcome::None => {}
                crate::updater::BannerActionOutcome::Dismissed
                | crate::updater::BannerActionOutcome::RuntimeActionDispatched => {
                    self.state.bump();
                }
                crate::updater::BannerActionOutcome::OpenUpdatesSettings => {
                    self.open_updates_settings();
                }
                crate::updater::BannerActionOutcome::RequestAppExit(_) => {
                    ctx.push_window_command(RuntimeWindowCommand::Close);
                }
            }
            return true;
        }
        false
    }

    fn handle_updater_host_action(
        &mut self,
        action: unbound_updater::BridgeHostAction,
        ctx: &mut AppContext,
    ) {
        match action {
            unbound_updater::BridgeHostAction::CopyToClipboard(text) => {
                ctx.clipboard_set(&text);
            }
            unbound_updater::BridgeHostAction::OpenExternalUrl(url) => {
                crate::updater::open_external_url(&url);
            }
            unbound_updater::BridgeHostAction::ExportNetworkProfileFile { suggested_toml } => {
                ctx.clipboard_set(&suggested_toml);
                self.state.settings_state.network.connectivity_status = Some(String::from(
                    "Exported redacted network profile TOML to clipboard",
                ));
                self.state.bump();
            }
            unbound_updater::BridgeHostAction::BrowseLocalPackageFile => {
                self.state.settings_state.updates.manual_download_expanded = Some(true);
                self.state.bump();
            }
            unbound_updater::BridgeHostAction::ImportNetworkProfileFile => {
                if let Some(raw) = ctx.clipboard_get() {
                    match self.updater.runtime().import_network_profile_str(&raw) {
                        Ok(view) => {
                            self.state.settings_state.network = view;
                            self.state.settings_state.network.connectivity_status =
                                Some(String::from("Imported network profile from clipboard"));
                        }
                        Err(err) => {
                            self.state.settings_state.network.connectivity_status =
                                Some(format!("Failed to import profile from clipboard: {err}"));
                        }
                    }
                    self.state.bump();
                }
            }
            unbound_updater::BridgeHostAction::RequestAppExitAfterHandoff(_) => {
                ctx.push_window_command(RuntimeWindowCommand::Close);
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
}
