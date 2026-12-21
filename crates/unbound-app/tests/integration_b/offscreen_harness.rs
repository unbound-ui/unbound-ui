//! L2 统一交互驱动与 L3 [`OffscreenTestHarness`] 端到端集成测试。

use unbound_app::testing::{HeadlessTestHarness, InteractionDriver};
use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
use unbound_math::{Rect, Vec2};
use unbound_widgets::button::emit_button;
use unbound_widgets::{ButtonDesc, ButtonVariant};

const BTN_KEY: u64 = 101;
const DRAG_KEY: u64 = 102;

#[derive(Default)]
struct CounterToggleApp;

struct CounterToggleState {
    clicks: u32,
    drags: u32,
    hook_runs: u32,
    scroll_y: f32,
}

impl Application for CounterToggleApp {
    type State = CounterToggleState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CounterToggleState {
            clicks: 0,
            drags: 0,
            hook_runs: 0,
            scroll_y: 0.0,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Click { node, .. } if node == BTN_KEY => {
                state.clicks += 1;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            AppEvent::DragEnd { node, .. } if node == DRAG_KEY => {
                state.drags += 1;
                DirtyFlags::PAINT
            }
            AppEvent::Wheel { delta, .. } => {
                state.scroll_y += delta.y;
                DirtyFlags::PAINT
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let mut btn = ButtonDesc::new(Rect::new(40.0, 40.0, 180.0, 48.0), "Toggle");
        btn.variant = if state.clicks % 2 == 0 {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        let control = view.ctx.control_state(BTN_KEY, false, false);
        let output = emit_button(BTN_KEY, &btn, control, &mut []);
        view.push(BTN_KEY, output);

        let drag_box = ButtonDesc::new(Rect::new(40.0, 120.0, 180.0, 48.0), "Drag");
        let drag_ctrl = view.ctx.control_state(DRAG_KEY, false, false);
        let drag_out = emit_button(DRAG_KEY, &drag_box, drag_ctrl, &mut []);
        view.push(DRAG_KEY, drag_out);
    }
}

#[test]
fn l2_headless_harness_unified_interaction_primitives_work() {
    let mut harness =
        HeadlessTestHarness::new(CounterToggleApp, 640, 480).with_on_before_render(|rt| {
            rt.state_mut().hook_runs += 1;
        });

    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().state().hook_runs, 1);

    harness.click(Vec2::new(130.0, 64.0));
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().state().clicks, 1);

    harness.drag(Vec2::new(100.0, 144.0), Vec2::new(220.0, 144.0), 4);
    harness.step_frames(1, 1.0 / 60.0);
    assert_eq!(harness.runtime().state().drags, 1);

    harness.key_tap(
        unbound_app::AppKey::Enter,
        unbound_app::Modifiers::default(),
    );
    harness.wheel(Vec2::new(100.0, 100.0), Vec2::new(0.0, 24.0));
    assert_eq!(harness.runtime().state().scroll_y, 24.0);

    harness.resize(Vec2::new(800.0, 600.0));
    assert_eq!(
        harness.runtime().context().viewport,
        Vec2::new(800.0, 600.0)
    );
}

#[cfg(feature = "offscreen-test")]
mod l3_offscreen {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use unbound_app::ExternalTextureHandle;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_gpu::{
        CustomViewportPass, ViewportId, ViewportPassContext, ViewportRenderPassDesc,
    };

    #[derive(Default)]
    struct ExternalTextureApp {
        handle: Option<ExternalTextureHandle>,
    }

    struct ExternalTextureState {
        uploaded: bool,
    }

    impl Application for ExternalTextureApp {
        type State = ExternalTextureState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ExternalTextureState { uploaded: false }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            if let Some(handle) = self.handle {
                view.image_external(
                    201,
                    handle,
                    Vec2::new(128.0, 128.0),
                    unbound_widgets::ObjectFit::Fill,
                );
            }
        }
    }

    #[derive(Debug)]
    struct SolidClearViewportPass {
        id: ViewportId,
        calls: Arc<AtomicU32>,
    }

    impl CustomViewportPass for SolidClearViewportPass {
        fn viewport_id(&self) -> ViewportId {
            self.id
        }

        fn render_pass_desc(&self) -> ViewportRenderPassDesc {
            let mut desc = ViewportRenderPassDesc::new(self.id);
            desc.clear_color = [0.1, 0.75, 0.25, 1.0];
            desc
        }

        fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {
            self.calls.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[derive(Default)]
    struct Viewport3dApp;

    impl Application for Viewport3dApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            let desc = unbound_widgets::CustomViewportDesc::new(ViewportId::new(1))
                .with_size(Vec2::new(160.0, 120.0));
            view.custom_viewport(301, desc);
        }
    }

    #[test]
    fn l3_offscreen_dual_window_text_atlases_isolated_and_pixels_preserved() {
        struct TextWindowApp {
            label: &'static str,
        }

        impl Application for TextWindowApp {
            type State = ();

            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }

            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.text_primary(101, self.label, 20.0, 600);
            }
        }

        let mut win1 = match OffscreenTestHarness::try_new(
            TextWindowApp {
                label: "Window One: Alpha 12345",
            },
            320,
            120,
        ) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 dual-window atlas isolation test: {reason}");
                return;
            }
            Err(err) => panic!("unexpected L3 init error for win1: {err}"),
        };

        let mut win2 = match OffscreenTestHarness::try_new(
            TextWindowApp {
                label: "Window Two: Omega 67890",
            },
            320,
            120,
        ) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 dual-window atlas isolation test: {reason}");
                return;
            }
            Err(err) => panic!("unexpected L3 init error for win2: {err}"),
        };

        assert!(
            !Arc::ptr_eq(win1.atlases(), win2.atlases()),
            "dual windows must own distinct AtlasSet instances"
        );

        let win1_before = win1.render_frame(1.0 / 60.0).expect("win1 initial frame");
        let win1_text_rect = win1
            .runtime()
            .widget_rect(101)
            .unwrap_or(Rect::new(0.0, 0.0, 320.0, 48.0));
        win1.assert_region_not_uniform(win1_text_rect, "win1_text_rendered");

        let win2_frame = win2.render_frame(1.0 / 60.0).expect("win2 frame");
        let win2_text_rect = win2
            .runtime()
            .widget_rect(101)
            .unwrap_or(Rect::new(0.0, 0.0, 320.0, 48.0));
        win2.assert_region_not_uniform(win2_text_rect, "win2_text_rendered");
        let win2_bg = win2_frame.pixel(319, 119);
        assert!(
            !win2_frame.region_is_uniform(win2_text_rect)
                && (0..win2_text_rect.width().ceil() as u32).any(|dx| {
                    (0..win2_text_rect.height().ceil() as u32).any(|dy| {
                        win2_frame.pixel(
                            win2_text_rect.origin.x as u32 + dx,
                            win2_text_rect.origin.y as u32 + dy,
                        ) != win2_bg
                    })
                }),
            "Window 2 text region must contain non-background pixels"
        );

        win1.runtime_mut().invalidate();
        let win1_after = win1.render_frame(1.0 / 60.0).expect("win1 after win2");
        assert_eq!(
            win1_after.diff_region_max_delta(&win1_before, win1_text_rect),
            0,
            "Window 1 text pixel fingerprint must remain identical after Window 2 renders"
        );
    }

    #[test]
    fn l3_offscreen_renders_click_diff_and_before_render_hook() {
        let mut harness = match OffscreenTestHarness::try_new(CounterToggleApp, 400, 300) {
            Ok(h) => h.with_on_before_render(|rt| {
                rt.state_mut().hook_runs += 1;
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 offscreen test: {reason}");
                return;
            }
            Err(err) => panic!("unexpected L3 init error: {err}"),
        };

        let first = harness.render_frame(1.0 / 60.0).expect("first frame");
        assert_eq!(first.width, 400);
        assert_eq!(first.height, 300);
        assert_eq!(harness.runtime().state().hook_runs, 1);

        let btn_rect = Rect::new(40.0, 40.0, 180.0, 48.0);
        harness.assert_region_not_uniform(btn_rect, "initial_button");

        harness.click(Vec2::new(130.0, 64.0));
        let second = harness.render_frame(1.0 / 60.0).expect("second frame");
        assert_eq!(harness.runtime().state().clicks, 1);
        assert_eq!(harness.runtime().state().hook_runs, 2);
        harness.assert_region_changed(&first, btn_rect, 0.1, "button_variant_toggled");
        assert_eq!(second.width, 400);

        harness.resize_target(512, 384).expect("resize target");
        let resized = harness.render_frame(1.0 / 60.0).expect("resized frame");
        assert_eq!(resized.width, 512);
        assert_eq!(resized.height, 384);
    }

    #[test]
    fn l3_offscreen_uploads_external_texture_via_before_render_and_renders_3d_pass() {
        let mut tex_harness =
            match OffscreenTestHarness::try_new(ExternalTextureApp::default(), 256, 256) {
                Ok(h) => h.with_on_before_render(|rt| {
                    if !rt.state().uploaded {
                        let mut rgba = Vec::with_capacity(64 * 64 * 4);
                        for y in 0..64u32 {
                            for x in 0..64u32 {
                                let r = ((x * 4) & 0xff) as u8;
                                let g = ((y * 4) & 0xff) as u8;
                                rgba.extend_from_slice(&[r, g, 200, 255]);
                            }
                        }
                        let handle = rt.asset_hub_mut().upload_external_rgba8(64, 64, true, rgba);
                        rt.application_mut().handle = Some(handle);
                        rt.state_mut().uploaded = true;
                        rt.invalidate();
                    }
                }),
                Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                    eprintln!("skipping L3 external texture test: {reason}");
                    return;
                }
                Err(err) => panic!("unexpected L3 init error: {err}"),
            };

        let _ = tex_harness
            .render_frame(1.0 / 60.0)
            .expect("render external tex");
        tex_harness.assert_region_not_uniform(
            Rect::new(0.0, 0.0, 128.0, 128.0),
            "external_texture_visible",
        );

        let calls = Arc::new(AtomicU32::new(0));
        let mut vp_harness = OffscreenTestHarness::try_new(Viewport3dApp, 320, 240)
            .expect("shared GPU already initialized")
            .with_viewport_pass(Box::new(SolidClearViewportPass {
                id: ViewportId::new(1),
                calls: Arc::clone(&calls),
            }))
            .expect("register custom 3d pass");
        vp_harness.step_frames(2, 1.0 / 60.0);
        assert!(
            vp_harness
                .last_report()
                .is_some_and(|r| r.active_custom_viewports >= 1),
            "3D viewport must be active in FrameReport"
        );
        assert!(
            calls.load(Ordering::Relaxed) >= 1,
            "CustomViewportPass::record_pass must be invoked"
        );
        let frame = vp_harness.last_frame().expect("3d frame");
        let px = frame.pixel(80, 60);
        assert!(
            px[1] > px[0] && px[1] > 100,
            "expected green 3D viewport clear pixel, got {px:?}"
        );
    }

    #[test]
    fn l3_offscreen_viewport_pass_factory_device_lost_recovery_order_and_first_frame_pixels() {
        use std::sync::Mutex;
        use unbound_gpu::{GpuError, ViewportDeviceContext};

        #[derive(Debug)]
        struct LifecycleViewportPass {
            id: ViewportId,
            generation: u32,
            clear_color: [f32; 4],
            scratch_buf: Option<ash::vk::Buffer>,
            events: Arc<Mutex<Vec<String>>>,
        }

        impl CustomViewportPass for LifecycleViewportPass {
            fn viewport_id(&self) -> ViewportId {
                self.id
            }

            fn render_pass_desc(&self) -> ViewportRenderPassDesc {
                let mut desc = ViewportRenderPassDesc::new(self.id);
                desc.clear_color = self.clear_color;
                desc
            }

            fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), GpuError> {
                let info = ash::vk::BufferCreateInfo::default()
                    .size(256)
                    .usage(ash::vk::BufferUsageFlags::UNIFORM_BUFFER)
                    .sharing_mode(ash::vk::SharingMode::EXCLUSIVE);
                // SAFETY: `dev.device` 在宿主生命周期内有效，创建的缓冲在 `on_detach` 中配对销毁。
                let buf =
                    unsafe { dev.device.create_buffer(&info, None) }.map_err(GpuError::Vulkan)?;
                dev.with_single_time_cmd(|_device, _cmd| Ok(()))?;
                self.scratch_buf = Some(buf);
                self.events.lock().expect("lock").push(format!(
                    "attach:{}:{}",
                    self.id.raw(),
                    self.generation
                ));
                Ok(())
            }

            fn on_detach(&mut self, dev: &ViewportDeviceContext<'_>) {
                if let Some(buf) = self.scratch_buf.take() {
                    // SAFETY: `buf` 由同一逻辑设备在 `on_attach` 中创建且尚未销毁。
                    unsafe { dev.device.destroy_buffer(buf, None) };
                }
                self.events.lock().expect("lock").push(format!(
                    "detach:{}:{}",
                    self.id.raw(),
                    self.generation
                ));
            }

            fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
        }

        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        let gen1 = Arc::new(AtomicU32::new(0));
        let gen2 = Arc::new(AtomicU32::new(0));

        let mut harness = match OffscreenTestHarness::try_new(Viewport3dApp, 320, 240) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 DeviceLost viewport pass recovery test: {reason}");
                return;
            }
            Err(err) => panic!("unexpected L3 init error: {err}"),
        };

        let events_1 = Arc::clone(&events);
        let gen1_ref = Arc::clone(&gen1);
        harness = harness
            .with_viewport_pass_factory(move || {
                let generation = gen1_ref.fetch_add(1, Ordering::SeqCst) + 1;
                let clear_color = if generation == 1 {
                    [0.10, 0.80, 0.20, 1.0]
                } else {
                    [0.15, 0.35, 0.92, 1.0]
                };
                Box::new(LifecycleViewportPass {
                    id: ViewportId::new(1),
                    generation,
                    clear_color,
                    scratch_buf: None,
                    events: Arc::clone(&events_1),
                })
            })
            .expect("register factory 1");

        let events_2 = Arc::clone(&events);
        let gen2_ref = Arc::clone(&gen2);
        harness = harness
            .with_viewport_pass_factory(move || {
                let generation = gen2_ref.fetch_add(1, Ordering::SeqCst) + 1;
                Box::new(LifecycleViewportPass {
                    id: ViewportId::new(2),
                    generation,
                    clear_color: [0.85, 0.25, 0.15, 1.0],
                    scratch_buf: None,
                    events: Arc::clone(&events_2),
                })
            })
            .expect("register factory 2");

        // 恢复前：第 1 帧注册视口槽位并渲染离屏目标，第 2 帧完成主 UI 合成。
        harness.step_frames(2, 1.0 / 60.0);
        let px_before = harness.last_frame().expect("frame before").pixel(80, 60);
        assert!(
            px_before[1] > px_before[2] && px_before[1] > 120,
            "expected green 3D viewport pixel before DeviceLost, got {px_before:?}"
        );

        // 模拟 DeviceLost 恢复：必须先对旧设备全部 Pass 执行 on_detach，再重建并重放工厂触发 on_attach。
        harness
            .simulate_device_lost_recovery()
            .expect("simulate DeviceLost recovery");

        let log = events.lock().expect("lock").clone();
        let detach_positions: Vec<usize> = log
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.starts_with("detach:").then_some(i))
            .collect();
        let reattach_positions: Vec<usize> = log
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.ends_with(":2").then_some(i))
            .collect();
        assert_eq!(
            detach_positions.len(),
            2,
            "all registered passes must receive on_detach before device teardown: {log:?}"
        );
        assert_eq!(
            reattach_positions.len(),
            2,
            "all registered factories must be replayed with on_attach after rebuild: {log:?}"
        );
        assert!(
            detach_positions
                .iter()
                .all(|d| reattach_positions.iter().all(|a| d < a)),
            "all on_detach callbacks must finish before post-recovery on_attach: {log:?}"
        );

        // 恢复后首帧：验证离屏回读像素直接恢复为第二代蓝色清屏。
        let _ = harness.render_frame(1.0 / 60.0).expect("first frame after");
        {
            let (_, renderer) = harness.runtime_and_renderer_mut();
            let rb = renderer
                .expect("renderer")
                .readback_viewport_rgba8(ViewportId::new(1))
                .expect("first-frame readback after DeviceLost");
            let px_rb = &rb.rgba8[0..4];
            assert!(
                px_rb[2] > px_rb[1] && px_rb[2] > 200,
                "expected blue offscreen readback on first frame after DeviceLost, got {px_rb:?}"
            );
        }

        // 随后一帧：验证主 UI 合成画布同步呈现第二代蓝色 3D 视口像素。
        let composited = harness
            .render_frame(1.0 / 60.0)
            .expect("composited frame after");
        let px_after = composited.pixel(80, 60);
        assert!(
            px_after[2] > px_after[1] && px_after[2] > 140,
            "expected blue composited 3D viewport pixel after DeviceLost, got {px_after:?}"
        );
    }

    #[test]
    fn l3_offscreen_supports_parallel_threads_without_device_conflict() {
        let handles: Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut harness =
                        match OffscreenTestHarness::try_new(CounterToggleApp, 240, 180) {
                            Ok(h) => h,
                            Err(OffscreenInitError::NoVulkanDevice(_)) => return,
                            Err(err) => panic!("unexpected init error: {err}"),
                        };
                    harness.step_frames(2, 1.0 / 60.0);
                    harness.click(Vec2::new(100.0, 60.0));
                    let _ = harness.render_frame(1.0 / 60.0).expect("render");
                    assert_eq!(harness.runtime().state().clicks, 1);
                })
            })
            .collect();
        for h in handles {
            h.join().expect("thread join");
        }
    }

    fn explorer_shell_descriptors() -> (
        unbound_widgets::tabs::TabsDesc,
        unbound_widgets::address_bar::AddressBarDesc,
        unbound_widgets::toolbar::ToolbarDesc,
    ) {
        use unbound_icons::FluentIcon;
        use unbound_widgets::address_bar::{ADDRESS_BAR_HEIGHT, AddressBarDesc, PathSegment};
        use unbound_widgets::tabs::{TabViewStyle, TabsDesc};
        use unbound_widgets::toolbar::{TOOLBAR_HEIGHT, ToolbarDesc, ToolbarItem};

        let mut tabs_desc = TabsDesc::new(Rect::new(0.0, 0.0, 820.0, 40.0), &["Home", "Workspace"])
            .with_style(TabViewStyle::ShellChrome);
        tabs_desc.z = 720;

        let addr_desc = AddressBarDesc::with_path_segments(
            Rect::new(12.0, 48.0, 936.0, ADDRESS_BAR_HEIGHT),
            "C:/Workspace/Assets/Shaders",
            vec![
                PathSegment::new("C:", "C:").with_icon(FluentIcon::Folder),
                PathSegment::new("Workspace", "C:/Workspace"),
                PathSegment::new("Assets", "C:/Workspace/Assets"),
                PathSegment::new("Shaders", "C:/Workspace/Assets/Shaders").with_subfolders(false),
            ],
        )
        .with_nav_buttons(true)
        .with_nav_state(true, true, true)
        .with_refresh(true)
        .with_history_paths(vec!["C:/Users/Alice".to_owned()])
        .with_search("Search Shaders")
        .with_z(720);

        let items = vec![
            ToolbarItem::button(3001, "New").with_width(88.0),
            ToolbarItem::separator(),
            ToolbarItem::button(3002, "Cut").with_width(80.0),
            ToolbarItem::button(3003, "Copy").with_width(80.0),
            ToolbarItem::button(3004, "Paste").with_width(84.0),
            ToolbarItem::button(3005, "Rename").with_width(92.0),
            ToolbarItem::button(3006, "Share").with_width(84.0),
            ToolbarItem::button(3007, "Delete").with_width(88.0),
            ToolbarItem::separator(),
            ToolbarItem::button(3008, "Sort").with_width(88.0),
            ToolbarItem::button(3009, "View").with_width(88.0),
            ToolbarItem::button(3010, "Filter").with_width(88.0),
            ToolbarItem::spacer(),
            ToolbarItem::toggle(3100, "Details")
                .with_width(96.0)
                .pinned_right(),
            ToolbarItem::toggle(3101, "Preview")
                .with_width(96.0)
                .pinned_right(),
        ];
        let mut tb_desc = ToolbarDesc::new(Rect::new(0.0, 92.0, 960.0, TOOLBAR_HEIGHT), items);
        tb_desc.z = 720;
        (tabs_desc, addr_desc, tb_desc)
    }

    #[derive(Default)]
    struct Win11ExplorerTopShellApp {
        mica_alt_backdrop: Option<ExternalTextureHandle>,
    }

    struct Win11ExplorerTopShellState {
        backdrop_uploaded: bool,
    }

    impl Application for Win11ExplorerTopShellApp {
        type State = Win11ExplorerTopShellState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Win11ExplorerTopShellState {
                backdrop_uploaded: false,
            }
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
            use unbound_widgets::address_bar::{AddressBarState, emit_address_bar};
            use unbound_widgets::tabs::{TabsState, TabsTokens, emit_tab, emit_tabs_strip};
            use unbound_widgets::toolbar::{
                ToolbarState, ToolbarTokens, emit_toolbar, emit_toolbar_item, emit_toolbar_overflow,
            };
            use unbound_widgets::{ControlState, ObjectFit};

            if let Some(handle) = self.mica_alt_backdrop {
                view.image_external(400, handle, Vec2::new(960.0, 200.0), ObjectFit::Fill);
            }

            let (tabs_desc, addr_desc, tb_desc) = explorer_shell_descriptors();

            // 1. 融合标签栏（TabView ShellChrome）
            let tabs_state = TabsState::new(0);
            let tabs_tokens = TabsTokens::shell_chrome();
            view.push(1000, emit_tabs_strip(&tabs_desc, &tabs_state, tabs_tokens));
            for idx in 0..tabs_desc.count() {
                view.push(
                    1010 + idx as u64,
                    emit_tab(
                        &tabs_desc,
                        &tabs_state,
                        idx,
                        ControlState::default(),
                        &[],
                        tabs_tokens,
                    ),
                );
            }

            // 2. AddressBar（960px 窄窗布局）
            let addr_state = AddressBarState::new();
            view.push(
                2000,
                emit_address_bar(2000, &addr_desc, &addr_state, ControlState::default(), &[]),
            );

            // 3. CommandBar（48px 行高 + 中间可溢出项 + 右侧固定主操作区）
            let mut tb_state = ToolbarState::new();
            tb_state.toggle(3100);
            let tb_layout = tb_desc.layout();
            let tb_tokens = ToolbarTokens::standard();
            view.push(3000, emit_toolbar(&tb_desc, tb_tokens));
            for (idx, rect_opt) in tb_layout.rects.iter().enumerate() {
                if let Some(r) = rect_opt {
                    view.push(
                        3200 + idx as u64,
                        emit_toolbar_item(
                            &tb_desc,
                            &tb_state,
                            idx,
                            *r,
                            ControlState::default(),
                            &[],
                            tb_tokens,
                        ),
                    );
                }
            }
            if let Some(ov_r) = tb_layout.overflow {
                view.push(
                    3999,
                    emit_toolbar_overflow(
                        3999,
                        ov_r,
                        ControlState::default(),
                        tb_tokens,
                        tb_desc.z,
                    ),
                );
            }
        }
    }

    #[test]
    fn l3_offscreen_win11_explorer_metrics_zero_clipping_and_low_saturation_topbar() {
        use unbound_backdrop::{MaterialKind, MicaRequest, generate_from_rgba8};
        use unbound_theme::ThemeKind;
        use unbound_widgets::address_bar::compute_layout as compute_address_bar_layout;
        use unbound_widgets::tabs::TabsState;

        let mut harness =
            match OffscreenTestHarness::try_new(Win11ExplorerTopShellApp::default(), 960, 200) {
                Ok(h) => h.with_on_before_render(|rt| {
                    rt.set_theme(ThemeKind::Dark);
                    if !rt.state().backdrop_uploaded {
                        // 构造高饱和彩色壁纸经深色 MicaAlt 配方压色后上传，验证真实顶栏叠色效果
                        let vivid_w = 128u32;
                        let vivid_h = 64u32;
                        let mut vivid_rgba = Vec::with_capacity((vivid_w * vivid_h * 4) as usize);
                        for _ in 0..(vivid_w * vivid_h) {
                            vivid_rgba.extend_from_slice(&[255, 32, 112, 255]);
                        }
                        let mut req = MicaRequest::new(960, 200, true);
                        req.material = MaterialKind::MicaAlt;
                        req.max_width = 128;
                        req.sigma = 8.0;
                        let mica_rgba = generate_from_rgba8(vivid_w, vivid_h, vivid_rgba, &req)
                            .expect("generate dark MicaAlt backdrop");
                        let handle = rt
                            .asset_hub_mut()
                            .upload_external_rgba8(128, 27, true, mica_rgba);
                        rt.application_mut().mica_alt_backdrop = Some(handle);
                        rt.state_mut().backdrop_uploaded = true;
                        rt.invalidate();
                    }
                }),
                Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                    eprintln!("skipping L3 win11 explorer metrics test: {reason}");
                    return;
                }
                Err(err) => panic!("unexpected L3 init error: {err}"),
            };

        let frame = harness
            .render_frame(1.0 / 60.0)
            .expect("render win11 shell");
        assert_eq!(frame.width, 960);
        assert_eq!(frame.height, 200);

        if let Some(dir) = std::env::var_os("UNBOUND_L3_SHOT_DIR") {
            let shot_path = std::path::PathBuf::from(dir).join("win11_explorer_960_dark.png");
            frame.save_png(&shot_path).expect("save l3 screenshot");
        }

        let (tabs_desc, addr_desc, tb_desc) = explorer_shell_descriptors();

        // 1. 断言 TabView 在 960px 下零越界且激活标签页已渲染
        assert!(tabs_desc.rect.max().x <= 960.0 + 1e-3);
        let tabs_state = TabsState::new(0);
        let first_tab_r = tabs_desc.tab_rect(0, tabs_state.scroll_x);
        assert!(first_tab_r.max().x <= tabs_desc.rect.max().x + 1e-3);
        harness.assert_region_not_uniform(first_tab_r, "tab_view_active_tab_rendered");

        // 2. 断言 AddressBar 导航按钮间距、搜索框比例与无常驻下拉箭头，且离屏像素非空
        let addr_layout = compute_address_bar_layout(&addr_desc);
        assert!(addr_layout.history_dropdown_rect.is_none());
        let back_r = addr_layout.back_rect.expect("back_rect");
        let fwd_r = addr_layout.forward_rect.expect("forward_rect");
        let ref_r = addr_layout.refresh_rect.expect("refresh_rect");
        assert!((32.0..=34.0).contains(&back_r.width()));
        assert!((back_r.height() - 32.0).abs() < f32::EPSILON);
        assert!((4.0..=6.0).contains(&(fwd_r.origin.x - back_r.max().x)));
        assert!(fwd_r.center().x - back_r.center().x >= 38.0);
        let nav_to_addr = addr_layout.address_rect.origin.x - ref_r.max().x;
        assert!((8.0..=12.0).contains(&nav_to_addr));
        let sr = addr_layout.search_rect.expect("search_rect");
        assert!((240.0..=300.0).contains(&sr.width()));
        assert!(((sr.origin.x - addr_layout.address_rect.max().x) - 8.0).abs() < 1e-3);
        harness.assert_region_not_uniform(back_r, "address_bar_nav_back_rendered");
        harness.assert_region_not_uniform(addr_layout.address_rect, "address_bar_box_rendered");
        harness.assert_region_not_uniform(sr, "address_bar_search_rendered");

        // 3. 断言 CommandBar 在 960px 宽度下自动溢出且右侧固定区零裁切
        let tb_layout = tb_desc.layout();
        let ov_r = tb_layout.overflow.expect("overflow button at 960");
        assert!(!tb_layout.hidden.is_empty());
        let p_last = tb_layout.rects[14].expect("last pinned_right item");
        assert!(p_last.max().x <= 960.0 + 1e-3);
        harness.assert_region_not_uniform(ov_r, "command_bar_overflow_dots_rendered");
        harness.assert_region_not_uniform(
            tb_layout.rects[13].expect("active pinned toggle"),
            "command_bar_pinned_toggle_rendered",
        );

        // 4. 断言高饱和壁纸经深色 MicaAlt 合成后的顶栏空余区域呈低饱和中性灰基调
        for y in 6..34u32 {
            for x in [620u32, 700, 860, 920] {
                let px = frame.pixel(x, y);
                let max_c = px[0].max(px[1]).max(px[2]);
                let min_c = px[0].min(px[1]).min(px[2]);
                assert!(
                    max_c - min_c <= 8,
                    "dark MicaAlt topbar pixel ({x},{y})={px:?} must remain low-saturation neutral gray"
                );
                assert!(
                    max_c <= 64,
                    "dark MicaAlt topbar pixel ({x},{y})={px:?} must remain dark"
                );
            }
        }
    }
}

/// L2 回归：连续两次触发多窗格分屏重排后，校验所有字形图元的 UV、图集页索引、载荷边界与局部裁剪表合法性。
#[test]
fn l2_consecutive_double_split_reflow_preserves_glyph_uvs_and_clips() {
    use unbound_app::testing::HeadlessTestHarness;
    use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
    use unbound_gpu::data::{CLIP_NONE, PrimType};
    use unbound_text::TextStyle;
    use unbound_widgets::{DockTab, DockTree, DockZone};

    struct DoubleSplitState {
        stage: u8,
        dock: DockTree,
        second_group: usize,
    }

    struct DoubleSplitApp;

    impl Application for DoubleSplitApp {
        type State = DoubleSplitState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let tree = DockTree::new(vec![
                DockTab::new(2001, "Alpha Pane"),
                DockTab::new(2002, "Beta Tab"),
            ]);
            DoubleSplitState {
                stage: 0,
                dock: tree,
                second_group: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key { pressed: true, .. } = event {
                state.stage += 1;
                if state.stage == 1 {
                    if let Some(g2) = state.dock.insert(
                        0,
                        DockZone::Right,
                        vec![DockTab::new(2003, "Gamma Split")],
                    ) {
                        state.second_group = g2;
                    }
                } else if state.stage == 2 {
                    let _ = state.dock.insert(
                        state.second_group,
                        DockZone::Bottom,
                        vec![DockTab::new(2004, "Delta Nested")],
                    );
                }
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.split_pane(
                10,
                false,
                |ui| {
                    ui.text(
                        21,
                        format!("Stage {} Left", state.stage),
                        TextStyle::sized(14.0),
                    );
                    if state.stage >= 1 {
                        ui.text(22, "First Split Content", TextStyle::sized(14.0));
                    }
                },
                |ui| {
                    ui.text(
                        30,
                        format!(
                            "Dock panes: {}",
                            state
                                .dock
                                .layout(unbound_math::Rect::new(0.0, 0.0, 400.0, 480.0))
                                .len()
                        ),
                        TextStyle::sized(14.0),
                    );
                    if state.stage >= 2 {
                        ui.text(23, "Second Split Content", TextStyle::sized(14.0));
                    }
                },
            );
        }
    }

    let mut harness = HeadlessTestHarness::new(DoubleSplitApp, 800, 480);
    harness.step_frames(1, 1.0 / 60.0);
    harness.key_tap(
        unbound_app::AppKey::Enter,
        unbound_app::Modifiers::default(),
    );
    harness.step_frames(1, 1.0 / 60.0);
    harness.key_tap(
        unbound_app::AppKey::Enter,
        unbound_app::Modifiers::default(),
    );
    harness.step_frames(1, 1.0 / 60.0);

    let scene = harness.runtime().scene();
    let payloads = &scene.payloads;
    let clips = &scene.clips;
    let mut glyph_count = 0usize;
    for prim in &scene.primitives {
        if prim.clip_idx != CLIP_NONE {
            assert!(
                (prim.clip_idx as usize) < clips.len(),
                "clip_idx {} out of bounds (len={})",
                prim.clip_idx,
                clips.len()
            );
        }
        if prim.prim_type() == PrimType::Glyph || prim.prim_type() == PrimType::GlyphColor {
            glyph_count += 1;
            let pidx = prim.extra_payload_idx as usize;
            assert!(
                pidx < payloads.len(),
                "glyph payload_idx {pidx} out of bounds (len={})",
                payloads.len()
            );
            let pl = payloads[pidx];
            assert!(
                pl.p0[0] >= 0.0 && pl.p0[0] < pl.p1[0] && pl.p1[0] <= 1.0,
                "invalid glyph u range: {:?}..{:?}",
                pl.p0[0],
                pl.p1[0]
            );
            assert!(
                pl.p0[1] >= 0.0 && pl.p0[1] < pl.p1[1] && pl.p1[1] <= 1.0,
                "invalid glyph v range: {:?}..{:?}",
                pl.p0[1],
                pl.p1[1]
            );
            assert!(
                prim.border_token_or_tex < 64,
                "glyph atlas layer {} out of bounds",
                prim.border_token_or_tex
            );
        }
    }
    assert!(
        glyph_count > 0 || !scene.primitives.is_empty(),
        "double split reflow scene validated"
    );
}

/// L3 回归：连续两次分屏重排后离屏渲染回读，验证全部窗格文本像素完整无乱码/花块。
#[cfg(feature = "offscreen-test")]
#[test]
fn l3_consecutive_double_split_reflow_renders_all_panes_cleanly() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
    use unbound_math::Rect;
    use unbound_text::TextStyle;
    use unbound_widgets::{DockTab, DockTree, DockZone, TabsDesc};

    struct L3SplitState {
        stage: u8,
        dock: DockTree,
        second_group: usize,
    }

    struct L3SplitApp;

    impl Application for L3SplitApp {
        type State = L3SplitState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            let tree = DockTree::new(vec![DockTab::new(2001, "Alpha Pane")]);
            L3SplitState {
                stage: 0,
                dock: tree,
                second_group: 0,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key { pressed: true, .. } = event {
                state.stage += 1;
                if state.stage == 1 {
                    if let Some(g2) = state.dock.insert(
                        0,
                        DockZone::Right,
                        vec![DockTab::new(2003, "Beta Split")],
                    ) {
                        state.second_group = g2;
                    }
                } else if state.stage == 2 {
                    let _ = state.dock.insert(
                        state.second_group,
                        DockZone::Bottom,
                        vec![DockTab::new(2004, "Gamma Nested")],
                    );
                }
                return EventOutcome::new(DirtyFlags::ALL);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            for (idx, pane) in state
                .dock
                .layout(Rect::new(0.0, 0.0, 800.0, 480.0))
                .into_iter()
                .enumerate()
            {
                let bar = pane.tab_bar();
                let labels: Vec<&str> = pane.tabs.iter().map(|t| t.title.as_str()).collect();
                ui.add_with_layout(
                    100 + idx as u64,
                    unbound_abi::RawNodeDesc::container().absolute().bounds(
                        bar.origin.x,
                        bar.origin.y,
                        bar.size.x,
                        bar.size.y,
                    ),
                    TabsDesc::new(bar, &labels),
                );
            }
            ui.text(
                40,
                format!("Header Stage {}", state.stage),
                TextStyle::sized(14.0),
            );
        }
    }

    let mut harness = match OffscreenTestHarness::try_new(L3SplitApp, 800, 480) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping L3 double split reflow test: {reason}");
            return;
        }
        Err(err) => panic!("unexpected L3 init error: {err}"),
    };

    let _f0 = harness.render_frame(1.0 / 60.0).expect("render stage 0");
    harness.key_tap(
        unbound_app::AppKey::Enter,
        unbound_app::Modifiers::default(),
    );
    let _f1 = harness.render_frame(1.0 / 60.0).expect("render stage 1");
    harness.key_tap(
        unbound_app::AppKey::Enter,
        unbound_app::Modifiers::default(),
    );
    let f2 = harness.render_frame(1.0 / 60.0).expect("render stage 2");
    assert_eq!(f2.width, 800);
    assert_eq!(f2.height, 480);

    // 验证三次重排后左半区（pane1）与右半区上下两个窗格（pane2、pane3）标签栏均清晰渲染。
    harness.assert_region_not_uniform(
        Rect::new(0.0, 0.0, 380.0, 36.0),
        "pane1_tab_after_double_split",
    );
    harness.assert_region_not_uniform(
        Rect::new(400.0, 0.0, 380.0, 36.0),
        "pane2_tab_after_double_split",
    );
    harness.assert_region_not_uniform(
        Rect::new(400.0, 240.0, 380.0, 36.0),
        "pane3_tab_after_double_split",
    );
}

/// L2/L3 回归：验证 `SplitPane` 拖拽调比与 `DockDragProxy` 无外部预塑形字形时的文本可见性。
#[cfg(feature = "offscreen-test")]
#[test]
fn l3_split_pane_drag_and_drag_proxy_text_visibility() {
    use std::sync::{Arc, Mutex};
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_app::{AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder};
    use unbound_math::{Rect, Vec2};
    use unbound_text::TextStyle;
    use unbound_widgets::{DockDragProxy, DockOverlayTokens, ScrollAxis, SplitPane};

    struct SplitAndProxyApp {
        ratio_log: Arc<Mutex<Vec<f32>>>,
    }

    impl Application for SplitAndProxyApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let log = Arc::clone(&self.ratio_log);
            let split =
                SplitPane::with_rect(Rect::new(0.0, 0.0, 640.0, 360.0), ScrollAxis::Horizontal)
                    .with_ratio(0.5)
                    .with_ratio_bounds(0.25, 0.75)
                    .with_handle_size(8.0)
                    .with_divider_size(2.0)
                    .on_ratio_change(move |r| {
                        log.lock().expect("lock").push(r);
                    });

            ui.split_pane_with(
                10,
                split,
                |ui| {
                    ui.text(11, "Left Pane", TextStyle::sized(14.0));
                },
                |ui| {
                    ui.text(12, "Right Pane", TextStyle::sized(14.0));
                },
            );
            let proxy = DockDragProxy::new("Inspector Tab", Vec2::new(180.0, 120.0));
            ui.drag_proxy(20, &proxy, DockOverlayTokens::standard(), &[]);
        }
    }

    let ratio_log = Arc::new(Mutex::new(Vec::new()));
    let mut harness = match OffscreenTestHarness::try_new(
        SplitAndProxyApp {
            ratio_log: Arc::clone(&ratio_log),
        },
        640,
        360,
    ) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping L3 split_pane_drag_and_drag_proxy_text_visibility: {reason}");
            return;
        }
        Err(err) => panic!("unexpected L3 init error: {err}"),
    };

    let frame1 = harness
        .render_frame(1.0 / 60.0)
        .expect("render initial frame");
    assert_eq!(frame1.width, 640);

    // 验证 DockDragProxy 悬浮卡片区域已渲染非均匀像素（背景/边框/文本）。
    harness.assert_region_not_uniform(
        Rect::new(180.0, 120.0, 180.0, 44.0),
        "dock_drag_proxy_card_rendered",
    );

    // 拖拽 SplitPane 分隔条（x=320 -> x=460）。
    harness.drag(Vec2::new(320.0, 180.0), Vec2::new(460.0, 180.0), 4);

    let _frame2 = harness
        .render_frame(1.0 / 60.0)
        .expect("render after split drag");
    let ratios = ratio_log.lock().expect("lock");
    assert!(
        !ratios.is_empty(),
        "dragging SplitPane divider must emit ratio change callback"
    );
    let last = *ratios.last().expect("last ratio");
    assert!(
        last > 0.5 && last <= 0.75 + 1e-3,
        "dragged ratio {last} must increase and clamp at max_ratio=0.75"
    );
}

/// L3 回归：验证启用 `Tabbed` / `Mica` 原生后景时，根清屏与融合标题栏/标签栏保持合法透明通路。
#[cfg(feature = "offscreen-test")]
#[test]
fn l3_tabbed_mica_backdrop_title_bar_and_fused_tabs_preserve_transparent_clear() {
    use unbound_abi::{Dim, RawNodeDesc};
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_app::{
        AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ViewBuilder,
        WindowBackdropMaterial,
    };
    use unbound_math::Rect;
    use unbound_theme::ThemeKind;
    use unbound_widgets::{TabItem, TabViewStyle, TabWidthMode, TabsDesc, TitleBarChrome};

    struct BackdropChromeApp;

    impl Application for BackdropChromeApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 融合标题栏背景（Token::HEADER_BG）
            ui.add_with_layout(
                10,
                RawNodeDesc::container()
                    .width(Dim::px(640.0))
                    .height(Dim::px(40.0)),
                TitleBarChrome::new(true),
            );
            // 融合标签栏（TabViewStyle::ShellChrome）
            let tabs = TabsDesc::new(Rect::new(8.0, 0.0, 420.0, 40.0), &[])
                .with_items(vec![TabItem::new(101, "Alpha"), TabItem::new(102, "Beta")])
                .with_style(TabViewStyle::ShellChrome)
                .with_width_mode(TabWidthMode::adaptive_default());
            ui.tabs(20, tabs);
        }
    }

    for material in [WindowBackdropMaterial::Tabbed, WindowBackdropMaterial::Mica] {
        let mut harness = match OffscreenTestHarness::try_new(BackdropChromeApp, 640, 120) {
            Ok(h) => h.with_on_before_render(move |rt| {
                rt.set_theme(ThemeKind::Dark);
                rt.set_backdrop(Some(material));
            }),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 tabbed/mica transparency test: {reason}");
                return;
            }
            Err(err) => panic!("unexpected L3 init error: {err}"),
        };

        let frame = harness
            .render_frame(1.0 / 60.0)
            .expect("render tabbed/mica chrome");

        // 标题栏与标签栏右侧空白区域必须保持全透明（alpha == 0），不得被不透明黑底遮挡。
        for y in 8..32u32 {
            for x in [480u32, 540, 600] {
                let px = frame.pixel(x, y);
                assert_eq!(
                    px[3], 0,
                    "{material:?} titlebar empty pixel ({x},{y})={px:?} must remain transparent (alpha=0)"
                );
            }
        }
        // 激活标签页区域应有可见前景像素（使用布局后的实际控件矩形）。
        let tabs_rect = harness
            .runtime()
            .widget_rect(20)
            .unwrap_or(Rect::new(8.0, 40.0, 420.0, 40.0));
        harness.assert_region_not_uniform(
            Rect::new(
                tabs_rect.origin.x + 4.0,
                tabs_rect.origin.y + 4.0,
                120.0_f32.min(tabs_rect.width() - 8.0),
                (tabs_rect.height() - 8.0).max(8.0),
            ),
            "fused_active_tab_rendered",
        );
    }
}

/// 回归测试（S0）：高 DPI `ctl resize 1440 900 --scale 1.5` 经 `settle_runtime` 后，
/// 离屏画布必须全物理像素区域完整渲染，右侧与底部不得残留空白/裁切区域。
#[cfg(all(feature = "control-plane", feature = "offscreen-test"))]
#[test]
fn l3_offscreen_high_dpi_resize_after_settle_renders_full_physical_canvas() {
    use unbound_app::control_plane::settle_runtime;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_theme::ThemeKind;

    struct FullCanvasMarkerApp;

    impl Application for FullCanvasMarkerApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            use unbound_abi::RawNodeDesc;

            let vp = ui.ctx.viewport;
            let corner_w = 160.0_f32.min(vp.x);
            let corner_h = 100.0_f32.min(vp.y);
            let top_h = (vp.y - corner_h).max(0.0);
            let left_w = (vp.x - corner_w).max(0.0);
            // 上半区深色底板铺满整幅逻辑宽度
            let bg_top = ButtonDesc::new(Rect::new(0.0, 0.0, vp.x, top_h), "")
                .with_variant(ButtonVariant::Secondary);
            ui.button(10, bg_top);
            // 底部行：左侧深色底板 + 右下角 160x100 强调色块（流式布局严格落于视口内）
            ui.container(12, RawNodeDesc::container().row(), |row| {
                let bg_left = ButtonDesc::new(Rect::new(0.0, 0.0, left_w, corner_h), "")
                    .with_variant(ButtonVariant::Secondary);
                row.button(13, bg_left);
                let corner = ButtonDesc::new(Rect::new(0.0, 0.0, corner_w, corner_h), "Corner")
                    .with_variant(ButtonVariant::Primary);
                row.button(11, corner);
            });
        }
    }

    let mut harness = match OffscreenTestHarness::try_new(FullCanvasMarkerApp, 800, 600) {
        Ok(h) => h.with_on_before_render(|rt| {
            rt.set_theme(ThemeKind::Dark);
        }),
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping L3 high-DPI resize test: {reason}");
            return;
        }
        Err(err) => panic!("unexpected L3 init error: {err}"),
    };

    // 首帧在 800x600 @ 1.0 渲染。
    let initial = harness.render_frame(0.0).expect("render initial 800x600");
    assert_eq!((initial.width, initial.height), (800, 600));

    // 模拟控制面 `ctl resize 1440 900 --scale 1.5`：先同步物理视口并走 `settle_runtime`，
    // 再调用 `resize_renderer_only(2160, 1350)` 与 `render_frame(0.0)`。
    let _ = harness
        .runtime_mut()
        .sync_physical_viewport(Vec2::new(2160.0, 1350.0), 1.5);
    let _ = settle_runtime(harness.runtime_mut(), true);
    harness
        .resize_renderer_only(2160, 1350)
        .expect("resize renderer to 2160x1350");

    let resized = harness
        .render_frame(0.0)
        .expect("render resized 2160x1350 frame");
    assert_eq!((resized.width, resized.height), (2160, 1350));

    // 右侧与底部边缘采样点必须呈现深色背景而非纯白未绘制空白。
    let right_edge_px = resized.pixel(2050, 450);
    let bottom_edge_px = resized.pixel(1080, 1280);
    assert_eq!(right_edge_px[3], 255, "right edge alpha must be opaque");
    assert_eq!(bottom_edge_px[3], 255, "bottom edge alpha must be opaque");
    assert!(
        right_edge_px[0] < 180 && right_edge_px[1] < 180 && right_edge_px[2] < 180,
        "right edge pixel must not be white/unrendered: {right_edge_px:?}"
    );
    assert!(
        bottom_edge_px[0] < 180 && bottom_edge_px[1] < 180 && bottom_edge_px[2] < 180,
        "bottom edge pixel must not be white/unrendered: {bottom_edge_px:?}"
    );

    // 右下角锚定色块（物理像素 [1920..2160, 1200..1350]）必须真实绘制且与底板颜色有明显差异。
    let corner_px = resized.pixel(2080, 1280);
    let diff = corner_px[0]
        .abs_diff(right_edge_px[0])
        .max(corner_px[1].abs_diff(right_edge_px[1]))
        .max(corner_px[2].abs_diff(right_edge_px[2]));
    assert!(
        diff > 25,
        "bottom-right accent marker was clipped or missing: corner={corner_px:?}, bg={right_edge_px:?}"
    );

    // 右下象限包含底板与色块边界，不得为纯色空白。
    assert!(
        !resized.region_is_uniform(Rect::new(1600.0, 950.0, 550.0, 390.0)),
        "bottom-right quadrant must not be uniform blank after high-DPI resize"
    );
}

/// 回归测试（S0）：离屏渲染在经历 `settle_runtime` 与高 DPI `resize` 后，
/// 标签页与按钮文字的字形图集批次不得丢失，文字区域必须具备清晰可见对比度像素。
#[cfg(all(feature = "control-plane", feature = "offscreen-test"))]
#[test]
fn l3_offscreen_tab_and_button_text_visible_after_settle_and_dpi_resize() {
    use unbound_app::control_plane::settle_runtime;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_theme::ThemeKind;
    use unbound_widgets::{TabItem, TabViewStyle, TabWidthMode, TabsDesc};

    const TABS_KEY: u64 = 201;
    const BUTTON_KEY: u64 = 202;

    struct TextVisibilityApp;

    impl Application for TextVisibilityApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let tabs = TabsDesc::new(Rect::new(16.0, 16.0, 360.0, 40.0), &[])
                .with_items(vec![
                    TabItem::new(1, "Overview"),
                    TabItem::new(2, "Inspector"),
                ])
                .with_style(TabViewStyle::ShellChrome)
                .with_width_mode(TabWidthMode::adaptive_default());
            ui.tabs(TABS_KEY, tabs);

            let btn = ButtonDesc::new(Rect::new(16.0, 80.0, 180.0, 40.0), "Apply Action")
                .with_variant(ButtonVariant::Primary);
            ui.button(BUTTON_KEY, btn);
        }
    }

    let mut harness = match OffscreenTestHarness::try_new(TextVisibilityApp, 640, 240) {
        Ok(h) => h.with_on_before_render(|rt| {
            rt.set_theme(ThemeKind::Light);
        }),
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping L3 offscreen text visibility test: {reason}");
            return;
        }
        Err(err) => panic!("unexpected L3 init error: {err}"),
    };

    // 在首次 GPU 渲染前故意先执行 `settle_runtime`（模拟控制面先查树/先操作再截图）；
    // 修复前该调用会排空并丢弃全部首帧字形 `atlas_uploads`，导致文字全透明不可见。
    let _ = settle_runtime(harness.runtime_mut(), true);
    let first = harness.render_frame(0.0).expect("render first 1.0x frame");

    let tabs_rect = harness
        .runtime()
        .widget_rect(TABS_KEY)
        .expect("tabs widget rect");
    let btn_rect = harness
        .runtime()
        .widget_rect(BUTTON_KEY)
        .expect("button widget rect");

    // 校验 1.0x 下标签栏与按钮内部存在清晰的文字像素对比度。
    let tabs_inner = Rect::new(
        tabs_rect.origin.x + 8.0,
        tabs_rect.origin.y + 8.0,
        (tabs_rect.width() - 16.0).max(40.0),
        (tabs_rect.height() - 16.0).max(12.0),
    );
    let btn_inner = Rect::new(
        btn_rect.origin.x + 12.0,
        btn_rect.origin.y + 8.0,
        (btn_rect.width() - 24.0).max(40.0),
        (btn_rect.height() - 16.0).max(12.0),
    );
    assert!(
        first.region_variance(tabs_inner) > 2.0,
        "1.0x tab text must be visible (variance={})",
        first.region_variance(tabs_inner)
    );
    assert!(
        first.region_variance(btn_inner) > 2.0,
        "1.0x button text must be visible (variance={})",
        first.region_variance(btn_inner)
    );

    // 切换至 1.5x 高 DPI 并经 `settle_runtime` 后再次渲染，验证新缩放比光栅化的字形同样可见。
    let _ = harness
        .runtime_mut()
        .sync_physical_viewport(Vec2::new(1440.0, 720.0), 1.5);
    let _ = settle_runtime(harness.runtime_mut(), true);
    harness
        .resize_renderer_only(1440, 720)
        .expect("resize to 1440x720 @ 1.5x");
    let hidpi = harness.render_frame(0.0).expect("render 1.5x frame");
    assert_eq!((hidpi.width, hidpi.height), (1440, 720));

    let tabs_rect_hi = harness
        .runtime()
        .widget_rect(TABS_KEY)
        .expect("hidpi tabs rect");
    let btn_rect_hi = harness
        .runtime()
        .widget_rect(BUTTON_KEY)
        .expect("hidpi button rect");
    let tabs_phys = Rect::new(
        (tabs_rect_hi.origin.x + 8.0) * 1.5,
        (tabs_rect_hi.origin.y + 8.0) * 1.5,
        ((tabs_rect_hi.width() - 16.0).max(40.0)) * 1.5,
        ((tabs_rect_hi.height() - 16.0).max(12.0)) * 1.5,
    );
    let btn_phys = Rect::new(
        (btn_rect_hi.origin.x + 12.0) * 1.5,
        (btn_rect_hi.origin.y + 8.0) * 1.5,
        ((btn_rect_hi.width() - 24.0).max(40.0)) * 1.5,
        ((btn_rect_hi.height() - 16.0).max(12.0)) * 1.5,
    );
    assert!(
        hidpi.region_variance(tabs_phys) > 2.0,
        "1.5x tab text must be visible after settle+resize (variance={})",
        hidpi.region_variance(tabs_phys)
    );
    assert!(
        hidpi.region_variance(btn_phys) > 2.0,
        "1.5x button text must be visible after settle+resize (variance={})",
        hidpi.region_variance(btn_phys)
    );
}
