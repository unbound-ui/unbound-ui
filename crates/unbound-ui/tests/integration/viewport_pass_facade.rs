//! `unbound-ui` 门面自定义 3D 视口 Pass 工厂注册与 `DeviceLost` 恢复集成测试（ADR-0090 / #1267）。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use unbound_math::Rect;
use unbound_ui::app::ViewportId;
use unbound_ui::canvas::UiCanvas;
use unbound_ui::desktop::{
    AppConfig, AppContext, FacadeAppAdapter, UnboundApp, ViewportPassRegistrar,
    collect_app_viewport_pass_factories,
};
use unbound_ui::gpu::{
    CustomViewportPass, RenderTargetMode, ViewportColorSpace, ViewportDeviceContext,
    ViewportPassContext, ViewportRenderPassDesc,
};
use unbound_ui::widgets::CustomViewportDesc;

#[derive(Debug)]
struct FacadeTestViewportPass {
    id: ViewportId,
    generation: u32,
    clear_color: [f32; 4],
    events: Arc<Mutex<Vec<String>>>,
}

impl CustomViewportPass for FacadeTestViewportPass {
    fn viewport_id(&self) -> ViewportId {
        self.id
    }

    fn render_pass_desc(&self) -> ViewportRenderPassDesc {
        let mut desc = ViewportRenderPassDesc::new(self.id);
        desc.clear_color = self.clear_color;
        desc
    }

    fn on_attach(&mut self, dev: &ViewportDeviceContext<'_>) -> Result<(), unbound_gpu::GpuError> {
        assert!(dev.frames_in_flight >= 2);
        self.events.lock().expect("lock").push(format!(
            "attach:{}:{}",
            self.id.raw(),
            self.generation
        ));
        Ok(())
    }

    fn on_detach(&mut self, _dev: &ViewportDeviceContext<'_>) {
        self.events.lock().expect("lock").push(format!(
            "detach:{}:{}",
            self.id.raw(),
            self.generation
        ));
    }

    fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
}

struct FacadeViewportApp {
    id: ViewportId,
    next_gen: Arc<AtomicU32>,
    events: Arc<Mutex<Vec<String>>>,
}

impl UnboundApp for FacadeViewportApp {
    fn title(&self) -> &str {
        "Viewport Pass Facade Test"
    }

    fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}

    fn register_viewport_pass_factory(&mut self, registrar: &mut ViewportPassRegistrar) {
        let id = self.id;
        let next_gen = Arc::clone(&self.next_gen);
        let events = Arc::clone(&self.events);
        registrar.register(move || {
            let generation = next_gen.fetch_add(1, Ordering::SeqCst) + 1;
            let clear_color = if generation == 1 {
                [0.15, 0.75, 0.25, 1.0]
            } else {
                [0.20, 0.45, 0.90, 1.0]
            };
            Box::new(FacadeTestViewportPass {
                id,
                generation,
                clear_color,
                events: Arc::clone(&events),
            })
        });
    }
}

#[test]
fn facade_reexports_custom_viewport_pass_v2_and_collects_factories() {
    assert_eq!(
        ViewportColorSpace::default(),
        ViewportColorSpace::SrgbEncodedUnorm8
    );
    assert_eq!(RenderTargetMode::default(), RenderTargetMode::HostManaged);

    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let next_gen = Arc::new(AtomicU32::new(0));
    let mut app = FacadeViewportApp {
        id: ViewportId::new(7),
        next_gen: Arc::clone(&next_gen),
        events: Arc::clone(&events),
    };

    let factories = collect_app_viewport_pass_factories(&mut app);
    assert_eq!(factories.len(), 1);
    let pass = factories[0]();
    assert_eq!(pass.viewport_id(), ViewportId::new(7));

    let mut adapter = FacadeAppAdapter::new(AppConfig::default(), app);
    let adapted_factories = adapter.collect_viewport_pass_factories();
    assert_eq!(adapted_factories.len(), 1);
}

#[cfg(feature = "offscreen")]
#[test]
fn facade_viewport_pass_factory_survives_device_lost_recovery() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_gpu::{Camera, PassLayer, SceneUpload};

    let empty_scene = |generation: u64| SceneUpload {
        primitives: &[],
        transforms: &[],
        clips: &[],
        payloads: &[],
        generation,
        camera: Camera::ui((160.0, 120.0), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: false,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };

    let events = Arc::new(Mutex::new(Vec::<String>::new()));
    let next_gen = Arc::new(AtomicU32::new(0));
    let id = ViewportId::new(11);
    let app = FacadeViewportApp {
        id,
        next_gen: Arc::clone(&next_gen),
        events: Arc::clone(&events),
    };

    let mut adapter = FacadeAppAdapter::new(AppConfig::default(), app);
    let factories = adapter.collect_viewport_pass_factories();
    assert_eq!(factories.len(), 1);

    let mut harness = match OffscreenTestHarness::try_new(adapter, 160, 120) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => return,
        Err(err) => panic!("unexpected offscreen init error: {err}"),
    };
    harness
        .register_boxed_viewport_pass_factories(factories)
        .expect("register facade factories");
    assert_eq!(*events.lock().expect("lock"), vec!["attach:11:1"]);

    // 同步离屏视口目标并完成首帧渲染。
    {
        let (_, renderer) = harness.runtime_and_renderer_mut();
        let renderer = renderer.expect("renderer");
        let mut desc = ViewportRenderPassDesc::new(id);
        desc.clear_color = [0.15, 0.75, 0.25, 1.0];
        renderer
            .sync_viewport_target(id, desc, Some((32, 24)))
            .expect("sync before recovery");
        renderer.render(&empty_scene(1)).expect("render before");
        let rb = renderer
            .readback_viewport_rgba8(id)
            .expect("readback before");
        let px = &rb.rgba8[0..4];
        assert!(
            px[1] > px[2] && px[1] > 150,
            "expected green before recovery, got {px:?}"
        );
    }

    // 触发 DeviceLost 恢复：必须先 detach 旧实例，再重放工厂 attach 新实例。
    harness
        .simulate_device_lost_recovery()
        .expect("device lost recovery");
    assert_eq!(
        *events.lock().expect("lock"),
        vec!["attach:11:1", "detach:11:1", "attach:11:2"]
    );

    // 恢复后首帧重新同步目标并核验离屏像素输出正常。
    {
        let (_, renderer) = harness.runtime_and_renderer_mut();
        let renderer = renderer.expect("renderer");
        let mut desc = ViewportRenderPassDesc::new(id);
        desc.clear_color = [0.20, 0.45, 0.90, 1.0];
        renderer
            .sync_viewport_target(id, desc, Some((32, 24)))
            .expect("sync after recovery");
        renderer.render(&empty_scene(2)).expect("render after");
        let rb = renderer
            .readback_viewport_rgba8(id)
            .expect("readback after");
        let px = &rb.rgba8[0..4];
        assert!(
            px[2] > px[1] && px[2] > 200,
            "expected blue first frame after recovery, got {px:?}"
        );
    }
}

struct CanvasCustomViewportApp {
    id: ViewportId,
    rect: Rect,
    clear_color: [f32; 4],
}

impl UnboundApp for CanvasCustomViewportApp {
    fn title(&self) -> &str {
        "UiCanvas CustomViewport End-to-End Test"
    }

    fn draw(&mut self, _ctx: &AppContext, canvas: &mut UiCanvas<'_>) {
        let desc = CustomViewportDesc::new(self.id)
            .with_size(self.rect.size)
            .with_border(0.0, unbound_theme::Token::NONE)
            .with_radius([0.0; 4])
            .with_alt("Canvas Custom Viewport");
        canvas.custom_viewport(self.rect, &desc);
    }

    fn register_viewport_pass_factory(&mut self, registrar: &mut ViewportPassRegistrar) {
        let id = self.id;
        let clear_color = self.clear_color;
        let events = Arc::new(Mutex::new(Vec::new()));
        registrar.register(move || {
            Box::new(FacadeTestViewportPass {
                id,
                generation: 1,
                clear_color,
                events: Arc::clone(&events),
            })
        });
    }
}

#[cfg(feature = "offscreen")]
#[test]
fn facade_ui_canvas_custom_viewport_mounts_and_composites_end_to_end() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    let id = ViewportId::new(29);
    let vp_rect = Rect::new(20.0, 20.0, 120.0, 80.0);
    let app = CanvasCustomViewportApp {
        id,
        rect: vp_rect,
        clear_color: [0.05, 0.80, 0.90, 1.0],
    };
    let mut adapter = FacadeAppAdapter::new(AppConfig::default(), app);
    let factories = adapter.collect_viewport_pass_factories();
    assert_eq!(factories.len(), 1);

    let mut harness = match OffscreenTestHarness::try_new(adapter, 180, 140) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => return,
        Err(err) => panic!("unexpected offscreen init error: {err}"),
    };
    harness
        .register_boxed_viewport_pass_factories(factories)
        .expect("register canvas custom viewport factory");

    let _ = harness.render_frame(0.016).expect("render first frame");
    let frame = harness
        .render_frame(0.016)
        .expect("render composited frame");

    assert!(
        harness.runtime().viewport_slot(id).is_some(),
        "UiCanvas::custom_viewport must trigger offscreen slot binding"
    );
    let inside = frame.pixel(80, 60);
    assert!(
        inside[1] > 150 && inside[2] > 160 && inside[0] < 90,
        "expected cyan composited custom viewport pixel at (80, 60), got {inside:?}"
    );
}
