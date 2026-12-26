use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use unbound_abi::RawNodeDesc;
use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness, shared_offscreen_gpu};
use unbound_app::{
    ActivePreviewCaptureTarget, AppContext, AppEvent, AppRuntime, Application,
    DEFAULT_SNAPSHOT_POOL_MAX_BYTES, DirtyFlags, Edges, EventOutcome, ExternalTextureDesc,
    ExternalTextureFilter, ExternalTextureHandle, HoverPreviewPhase, HoverPreviewSession,
    HoverPreviewStepInput, HoverPreviewTarget, MAX_SNAPSHOT_POOL_SLOTS,
    MemoryPressureBudgetCallback, PostFrameRoiCaptureTicket, PreviewCaptureGate,
    ResolvedPreviewTexture, SnapshotCacheKey, SnapshotCachePool, SnapshotCachePoolConfig,
    SnapshotEnvironment, SnapshotInsertOutcome, TabHoverPreviewCardDesc, TabPreviewMedia,
    TabPreviewTier, ViewBuilder, emit_tab_hover_preview_card, resolve_tab_preview_media,
};
use unbound_gpu::data::{
    BlendMode, CLIP_NONE, GpuPrimitiveInstance, GpuTransform, PassLayer, PrimFlags, PrimType,
    SubElement,
};
use unbound_gpu::frame::{Camera, Renderer, SceneUpload};
use unbound_gpu::snapshot::{PostFrameRoiCaptureRequest, SharedSnapshotTexture, SnapshotFeather};
use unbound_icons::FluentIcon;
use unbound_math::{Color, Rect, Vec2};
use unbound_text::{GlyphCache, TextEngine};
use unbound_theme::Token;
use unbound_widgets::{
    DragSnapshotCompositeConfig, IconSource, ObjectFit, OverlayMotionKind, Placement, TextCtx,
};

fn make_solid_snapshot(
    renderer: &mut Renderer,
    width: u32,
    height: u32,
    srgb: [u8; 3],
    generation: u64,
) -> SharedSnapshotTexture {
    let mut lut = vec![[0u16; 4]; 512];
    const COLOR_TOK: u16 = 410;
    lut[usize::from(COLOR_TOK)] = Color::from_srgb8(srgb[0], srgb[1], srgb[2], 255).to_rgba16f();
    renderer.write_theme(&lut).expect("write snapshot LUT");

    let prim = GpuPrimitiveInstance {
        chunk_id: [0, 0],
        local_pos: [0.0, 0.0],
        size: [width as f32, height as f32],
        corner_radii: [0, 0, 0, 0],
        border_width: 0,
        shadow_blur: 0,
        transform_idx: 0,
        clip_idx: CLIP_NONE,
        fill_token_or_uv: u32::from(COLOR_TOK),
        border_token_or_tex: u32::from(COLOR_TOK),
        prim_type_and_flags: GpuPrimitiveInstance::pack_type(
            PrimType::RoundedRect,
            BlendMode::Normal,
            PrimFlags::with_sub(SubElement::Background, PrimFlags::EMPTY).bits(),
        ),
        z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(1, 1.0),
        extra_payload_idx: 0,
    };
    let transforms = [GpuTransform::IDENTITY];
    let scene = SceneUpload {
        primitives: &[prim],
        transforms: &transforms,
        clips: &[],
        payloads: &[],
        generation,
        camera: Camera::ui((width as f32, height as f32), 1.0),
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges: &[],
        aux_changed: true,
        backdrops: &[],
        canvas_camera: None,
        canvas_primitive_count: 0,
    };
    renderer
        .rasterize_primitives_offscreen(
            &scene,
            [width as f32, height as f32],
            1.0,
            SnapshotFeather::NONE,
        )
        .expect("rasterize solid snapshot")
}

fn assert_rgb_within(actual: [u8; 4], expected: [u8; 3], max_delta: u8, label: &str) {
    let dr = (i16::from(actual[0]) - i16::from(expected[0])).unsigned_abs() as u8;
    let dg = (i16::from(actual[1]) - i16::from(expected[1])).unsigned_abs() as u8;
    let db = (i16::from(actual[2]) - i16::from(expected[2])).unsigned_abs() as u8;
    assert!(
        dr <= max_delta && dg <= max_delta && db <= max_delta,
        "{label}: actual RGBA={actual:?}, expected RGB={expected:?}, delta=({dr},{dg},{db}) > {max_delta}/255"
    );
}

#[test]
fn snapshot_cache_pool_dual_hard_cap_lru_bytes_and_slots() {
    let gpu = match shared_offscreen_gpu() {
        Ok(g) => g,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("shared_offscreen_gpu failed: {err}"),
    };
    let mut renderer = Renderer::new_shared(gpu, 256, 160).expect("create renderer");

    assert_eq!(DEFAULT_SNAPSHOT_POOL_MAX_BYTES, 16 * 1024 * 1024);
    assert_eq!(MAX_SNAPSHOT_POOL_SLOTS, 48);

    let env = SnapshotEnvironment::from_window_metrics(1, 1.0, [1280.0, 720.0], 0);
    let mut frame_gen = 1u64;

    let tex_bytes = 128 * 100 * 4;
    let byte_pool = SnapshotCachePool::new(SnapshotCachePoolConfig::new(
        tex_bytes * 3,
        MAX_SNAPSHOT_POOL_SLOTS,
    ));
    for raw_k in 1u64..=3 {
        let tex = make_solid_snapshot(&mut renderer, 128, 100, [0x2B, 0x2B, 0x2B], frame_gen);
        frame_gen += 1;
        let out = byte_pool.insert_or_overwrite(SnapshotCacheKey::new(raw_k), tex, raw_k, env);
        assert!(matches!(out, SnapshotInsertOutcome::Inserted { .. }));
    }
    assert_eq!(byte_pool.used_slots(), 3);
    assert_eq!(byte_pool.used_bytes(), tex_bytes * 3);

    assert!(byte_pool.get(SnapshotCacheKey::new(1)).is_some());

    let tex4 = make_solid_snapshot(&mut renderer, 128, 100, [0x3B, 0x82, 0xF6], frame_gen);
    frame_gen += 1;
    let out4 = byte_pool.insert_or_overwrite(SnapshotCacheKey::new(4), tex4, 4, env);
    assert!(matches!(
        out4,
        SnapshotInsertOutcome::Inserted {
            evicted_count: 1,
            ..
        }
    ));
    assert_eq!(byte_pool.used_slots(), 3);
    assert!(byte_pool.used_bytes() <= tex_bytes * 3);
    assert!(byte_pool.peek(SnapshotCacheKey::new(2)).is_none());
    assert!(byte_pool.peek(SnapshotCacheKey::new(1)).is_some());
    assert!(byte_pool.peek(SnapshotCacheKey::new(3)).is_some());
    assert!(byte_pool.peek(SnapshotCacheKey::new(4)).is_some());
    assert_eq!(byte_pool.drain_retired_textures().len(), 1);

    let shared_clone = byte_pool.clone();
    let hit_a = byte_pool.peek(SnapshotCacheKey::new(4)).expect("win A hit");
    let hit_b = shared_clone
        .peek(SnapshotCacheKey::new(4))
        .expect("win B hit");
    assert!(Arc::ptr_eq(&hit_a.texture, &hit_b.texture));

    let slot_pool = SnapshotCachePool::new(SnapshotCachePoolConfig::new(
        DEFAULT_SNAPSHOT_POOL_MAX_BYTES,
        128,
    ));
    assert_eq!(slot_pool.max_slots(), MAX_SNAPSHOT_POOL_SLOTS);
    for raw_k in 1u64..=52 {
        let tex = make_solid_snapshot(&mut renderer, 16, 16, [0x80, 0x80, 0x80], frame_gen);
        frame_gen += 1;
        let _ = slot_pool.insert_or_overwrite(SnapshotCacheKey::new(raw_k), tex, raw_k, env);
    }
    assert_eq!(slot_pool.used_slots(), MAX_SNAPSHOT_POOL_SLOTS);
    assert!(slot_pool.used_bytes() < DEFAULT_SNAPSHOT_POOL_MAX_BYTES);
    for evicted_k in 1u64..=4 {
        assert!(
            slot_pool.peek(SnapshotCacheKey::new(evicted_k)).is_none(),
            "key {evicted_k} should have been evicted by 48-slot cap"
        );
    }
    for kept_k in 5u64..=52 {
        assert!(
            slot_pool.peek(SnapshotCacheKey::new(kept_k)).is_some(),
            "key {kept_k} should remain resident"
        );
    }
    assert_eq!(slot_pool.drain_retired_textures().len(), 4);

    byte_pool.flush_retired_to_renderer(&mut renderer);
    slot_pool.flush_retired_to_renderer(&mut renderer);
    let _ = byte_pool.purge_all();
    let _ = slot_pool.purge_all();
    byte_pool.flush_retired_to_renderer(&mut renderer);
    slot_pool.flush_retired_to_renderer(&mut renderer);
    renderer.destroy();
}

struct DynamicGate {
    block_odd: AtomicBool,
}

impl PreviewCaptureGate for DynamicGate {
    fn allow_capture(&self, key: SnapshotCacheKey) -> bool {
        if self.block_odd.load(Ordering::SeqCst) {
            key.raw() % 2 == 0
        } else {
            true
        }
    }
}

struct DynamicBudget {
    budget_bytes: AtomicUsize,
}

impl MemoryPressureBudgetCallback for DynamicBudget {
    fn current_max_bytes(&self) -> usize {
        self.budget_bytes.load(Ordering::SeqCst)
    }
}

struct DummyApp;
impl Application for DummyApp {
    type State = ();
    fn init(&mut self, _: &mut AppContext) {}
    fn reduce(&mut self, _: &mut (), _: AppEvent, _: &mut AppContext) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
    fn view(&mut self, _: &(), ui: &mut ViewBuilder<'_>) {
        ui.container(1, RawNodeDesc::container().size(200.0, 120.0), |_| {});
    }
}

#[test]
fn snapshot_cache_pool_gate_purge_all_and_memory_pressure_shrink() {
    let gpu = match shared_offscreen_gpu() {
        Ok(g) => g,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("shared_offscreen_gpu failed: {err}"),
    };
    let mut renderer = Renderer::new_shared(gpu, 256, 160).expect("create renderer");
    let pool = SnapshotCachePool::with_defaults();
    let env = SnapshotEnvironment::from_window_metrics(1, 1.0, [1280.0, 720.0], 0);
    let mut frame_gen = 1u64;

    let gate = Arc::new(DynamicGate {
        block_odd: AtomicBool::new(true),
    });
    pool.set_capture_gate(Arc::clone(&gate) as Arc<dyn PreviewCaptureGate>);

    let blocked_tex = make_solid_snapshot(&mut renderer, 64, 64, [0xE0, 0x5A, 0x47], frame_gen);
    frame_gen += 1;
    let outcome = pool.insert_or_overwrite(SnapshotCacheKey::new(1), blocked_tex, 1, env);
    assert_eq!(outcome, SnapshotInsertOutcome::DeniedByGate);
    assert_eq!(pool.used_slots(), 0);
    assert_eq!(pool.used_bytes(), 0);

    let tex_bytes = 64 * 64 * 4;
    for raw_k in [2u64, 4, 6, 8] {
        let tex = make_solid_snapshot(&mut renderer, 64, 64, [0x3B, 0x82, 0xF6], frame_gen);
        frame_gen += 1;
        let out = pool.insert_or_overwrite(SnapshotCacheKey::new(raw_k), tex, raw_k, env);
        assert!(matches!(out, SnapshotInsertOutcome::Inserted { .. }));
    }
    assert_eq!(pool.used_slots(), 4);
    assert_eq!(pool.used_bytes(), tex_bytes * 4);

    let budget = Arc::new(DynamicBudget {
        budget_bytes: AtomicUsize::new(tex_bytes * 2),
    });
    pool.set_memory_pressure_budget_callback(
        Arc::clone(&budget) as Arc<dyn MemoryPressureBudgetCallback>
    );
    assert_eq!(pool.effective_max_bytes(), tex_bytes * 2);
    assert_eq!(pool.used_slots(), 2);
    assert!(pool.used_bytes() <= tex_bytes * 2);

    budget.budget_bytes.store(tex_bytes, Ordering::SeqCst);
    let evicted = pool.refresh_memory_budget();
    assert_eq!(evicted, 1);
    assert_eq!(pool.used_slots(), 1);
    assert_eq!(pool.used_bytes(), tex_bytes);

    budget.budget_bytes.store(0, Ordering::SeqCst);
    let evicted_zero = pool.refresh_memory_budget();
    assert_eq!(evicted_zero, 1);
    assert_eq!(pool.used_slots(), 0);
    assert_eq!(pool.used_bytes(), 0);

    pool.clear_memory_pressure_budget_callback();
    let mut runtime = AppRuntime::new(DummyApp, Vec2::new(320.0, 200.0));
    runtime.attach_snapshot_cache_pool(pool.clone());
    for raw_k in [2u64, 4] {
        let tex = make_solid_snapshot(&mut renderer, 64, 64, [0x2B, 0x2B, 0x2B], frame_gen);
        frame_gen += 1;
        let _ = pool.insert_or_overwrite(SnapshotCacheKey::new(raw_k), tex, raw_k, env);
        let resolved = runtime.resolve_preview_source(SnapshotCacheKey::new(raw_k), None);
        assert!(matches!(
            resolved,
            ResolvedPreviewTexture::L1WarmSnapshot(_)
        ));
    }
    let epoch_before = pool.purge_epoch();
    let cleared = pool.purge_all();
    assert_eq!(cleared, 2);
    assert_eq!(pool.used_bytes(), 0);
    assert_eq!(pool.used_slots(), 0);
    assert_eq!(pool.purge_epoch(), epoch_before + 1);

    let sync_report = runtime.sync_snapshot_cache_pool();
    assert_eq!(sync_report.released_handles, 2);
    assert_eq!(
        runtime.resolve_preview_source(SnapshotCacheKey::new(2), None),
        ResolvedPreviewTexture::L3MetadataFallback
    );

    pool.flush_retired_to_renderer(&mut renderer);
    renderer.destroy();
}

#[derive(Default)]
struct InPlaceOverwriteState {
    preview_handle: Option<ExternalTextureHandle>,
}

struct InPlaceOverwriteApp;

impl Application for InPlaceOverwriteApp {
    type State = InPlaceOverwriteState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            0x1905_1001,
            RawNodeDesc::container()
                .size(320.0, 200.0)
                .padding(Edges::all(16.0)),
            |ui| {
                if let Some(handle) = state.preview_handle {
                    let desc = ExternalTextureDesc::sharp(
                        handle,
                        Vec2::new(160.0, 100.0),
                        ObjectFit::Fill,
                    )
                    .with_filter(ExternalTextureFilter::Bilinear);
                    ui.image_external_with(0x1905_1002, desc);
                }
            },
        );
    }
}

#[test]
fn in_place_overwrite_preserves_tier1_zero_layout_paint_only() {
    let mut harness = match OffscreenTestHarness::try_new(InPlaceOverwriteApp, 320, 200) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    let pool = SnapshotCachePool::with_defaults();
    let key = SnapshotCacheKey::new(42);
    let env = SnapshotEnvironment::from_window_metrics(1, 1.0, [320.0, 200.0], 0);
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());

    let tex1 = {
        let (_, renderer_opt) = harness.runtime_and_renderer_mut();
        make_solid_snapshot(
            renderer_opt.expect("renderer"),
            160,
            100,
            [0x2B, 0x2B, 0x2B],
            1,
        )
    };
    let _ = pool.insert_or_overwrite(key, tex1, 1, env);
    let handle1 = match harness.runtime_mut().resolve_preview_source(key, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot, got {other:?}"),
    };
    harness.runtime_mut().state_mut().preview_handle = Some(handle1);
    let img1 = harness.render_frame(1.0 / 60.0).expect("render frame 1");
    assert_rgb_within(
        img1.pixel(96, 66),
        [0x2B, 0x2B, 0x2B],
        2,
        "initial snapshot #2B2B2B",
    );

    let tex2 = {
        let (_, renderer_opt) = harness.runtime_and_renderer_mut();
        make_solid_snapshot(
            renderer_opt.expect("renderer"),
            160,
            100,
            [0x3B, 0x82, 0xF6],
            2,
        )
    };
    let out = pool.insert_or_overwrite(key, tex2, 2, env);
    assert!(matches!(
        out,
        SnapshotInsertOutcome::OverwrittenInPlace { .. }
    ));
    let report = harness.runtime_mut().sync_snapshot_cache_pool();
    assert_eq!(report.overwritten_in_place, 1);
    assert_eq!(report.released_handles, 0);

    let img2 = harness.render_frame(1.0 / 60.0).expect("render frame 2");
    let layout_stats = harness.runtime().last_layout_stats();
    assert_eq!(
        layout_stats.boundaries_solved, 0,
        "in-place overwrite must stay Tier1ZeroLayout (0 boundaries solved)"
    );
    assert_eq!(
        layout_stats.nodes_visited, 0,
        "in-place overwrite must stay Tier1ZeroLayout (0 layout nodes visited)"
    );
    assert_rgb_within(
        img2.pixel(96, 66),
        [0x3B, 0x82, 0xF6],
        2,
        "overwritten snapshot #3B82F6",
    );
}

#[derive(Default)]
struct DeviceLostPreviewState {
    l1_handle: Option<ExternalTextureHandle>,
}

struct DeviceLostPreviewApp;

impl Application for DeviceLostPreviewApp {
    type State = DeviceLostPreviewState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            0x1905_2001,
            RawNodeDesc::container()
                .row()
                .size(480.0, 240.0)
                .fill(u32::from(Token::SURFACE.raw()))
                .padding(Edges::all(16.0))
                .gap(16.0),
            |ui| {
                ui.container(
                    0x1905_2002,
                    RawNodeDesc::container()
                        .size(200.0, 160.0)
                        .fill(u32::from(Token::ACCENT.raw())),
                    |_| {},
                );
                ui.container(
                    0x1905_2003,
                    RawNodeDesc::container()
                        .column()
                        .size(220.0, 160.0)
                        .fill(u32::from(Token::SURFACE_RAISED.raw()))
                        .padding(Edges::all(10.0))
                        .gap(6.0),
                    |ui| {
                        if let Some(handle) = state.l1_handle {
                            let desc = ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(200.0, 120.0),
                                ObjectFit::Fill,
                            );
                            ui.image_external_with(0x1905_2004, desc);
                        } else {
                            ui.text_primary(0x1905_2005, "Recovered Tab", 14.0, 600);
                            ui.text_muted(0x1905_2006, "L3 Metadata Fallback", 12.0);
                        }
                    },
                );
            },
        );
    }
}

#[test]
fn device_lost_recovery_degrades_to_l3_without_black_flash_and_recovers() {
    let mut harness = match OffscreenTestHarness::try_new(DeviceLostPreviewApp, 480, 240) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    let pool = SnapshotCachePool::with_defaults();
    let key = SnapshotCacheKey::new(7);
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());

    let env0 =
        SnapshotEnvironment::from_window_metrics(1, 1.0, [480.0, 240.0], pool.device_epoch());
    harness
        .runtime_mut()
        .request_post_frame_roi_capture(PostFrameRoiCaptureTicket {
            key,
            content_revision: 1,
            request: PostFrameRoiCaptureRequest::from_physical_rect([16, 16, 200, 160], 1.0),
            env: env0,
            purge_epoch: pool.purge_epoch(),
            scheduled_at_ms: 100.0,
        });
    let frame1 = harness
        .render_frame(1.0 / 60.0)
        .expect("render capture frame");
    let src_accent_px = frame1.pixel(116, 96);
    assert_eq!(
        pool.used_slots(),
        1,
        "post-frame ROI capture must populate pool"
    );

    let handle_before = match harness.runtime_mut().resolve_preview_source(key, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot before device lost, got {other:?}"),
    };
    harness.runtime_mut().state_mut().l1_handle = Some(handle_before);
    let frame2 = harness.render_frame(1.0 / 60.0).expect("render L1 preview");
    assert_rgb_within(
        frame2.pixel(330, 80),
        [src_accent_px[0], src_accent_px[1], src_accent_px[2]],
        3,
        "L1 preview must match live source ROI",
    );

    let epoch_before = pool.device_epoch();
    let _ = pool.on_device_lost();
    assert!(pool.is_recovering_from_device_lost());
    assert_eq!(pool.used_bytes(), 0);
    assert_eq!(pool.used_slots(), 0);
    assert_eq!(
        harness.runtime_mut().resolve_preview_source(key, None),
        ResolvedPreviewTexture::L3MetadataFallback
    );

    harness
        .simulate_device_lost_recovery()
        .expect("simulate_device_lost_recovery");
    assert!(!pool.is_recovering_from_device_lost());
    assert!(pool.device_epoch() > epoch_before);
    assert_eq!(
        harness.runtime_mut().resolve_preview_source(key, None),
        ResolvedPreviewTexture::L3MetadataFallback
    );

    harness.runtime_mut().state_mut().l1_handle = None;
    let frame_l3 = harness
        .render_frame(1.0 / 60.0)
        .expect("render L3 fallback");
    let card_bg = frame_l3.pixel(330, 150);
    assert!(
        card_bg[0] > 8 || card_bg[1] > 8 || card_bg[2] > 8,
        "L3 fallback card surface must not flash pure black: {card_bg:?}"
    );
    assert!(
        !frame_l3.region_is_uniform(Rect::new(240.0, 20.0, 200.0, 140.0)),
        "L3 fallback card must render structured metadata content"
    );

    let env_new =
        SnapshotEnvironment::from_window_metrics(1, 1.0, [480.0, 240.0], pool.device_epoch());
    harness
        .runtime_mut()
        .request_post_frame_roi_capture(PostFrameRoiCaptureTicket {
            key,
            content_revision: 2,
            request: PostFrameRoiCaptureRequest::from_physical_rect([16, 16, 200, 160], 1.0),
            env: env_new,
            purge_epoch: pool.purge_epoch(),
            scheduled_at_ms: 500.0,
        });
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("re-capture after recovery");
    let handle_after = match harness.runtime_mut().resolve_preview_source(key, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot after recovery, got {other:?}"),
    };
    harness.runtime_mut().state_mut().l1_handle = Some(handle_after);
    let frame_recovered = harness
        .render_frame(1.0 / 60.0)
        .expect("render recovered L1");
    assert_rgb_within(
        frame_recovered.pixel(330, 80),
        [src_accent_px[0], src_accent_px[1], src_accent_px[2]],
        3,
        "recovered L1 preview must match live source ROI",
    );
}

#[test]
fn hover_preview_session_timing_groups_children_bridge_and_suppression() {
    let mut session = HoverPreviewSession::new();
    let targets = [
        HoverPreviewTarget::new(1, 101, 1001).with_owned_node(2001),
        HoverPreviewTarget::new(1, 102, 1002).with_owned_node(2002),
        HoverPreviewTarget::new(1, 103, 1003),
        HoverPreviewTarget::new(2, 201, 1101),
    ];

    let t0 = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 0.0));
    assert!(!session.is_visible());
    assert!(matches!(session.phase(), HoverPreviewPhase::Pending { .. }));
    assert!(!t0.visibility_changed);

    let _ = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 399.0));
    assert!(!session.is_visible(), "399ms must not trigger preview yet");

    let t_show = session.step(HoverPreviewStepInput::new(Some(1001), &targets, 1.0));
    assert!(session.is_visible());
    assert!(t_show.visibility_changed);
    assert_eq!(session.active_tab(), Some((1, 101)));

    let t_child = session.step(HoverPreviewStepInput::new(Some(2001), &targets, 50.0));
    assert!(session.is_visible());
    assert!(!t_child.visibility_changed);
    assert_eq!(session.active_tab(), Some((1, 101)));

    let _ = session.step(HoverPreviewStepInput::new(None, &targets, 80.0));
    assert!(
        session.is_visible(),
        "within bridge grace window must stay visible"
    );
    let _ = session
        .step(HoverPreviewStepInput::new(None, &targets, 500.0).with_pointer_over_card(true));
    assert!(
        session.is_visible(),
        "pointer over preview card must keep card alive indefinitely"
    );
    assert_eq!(session.active_tab(), Some((1, 101)));

    let t_switch = session.step(HoverPreviewStepInput::new(Some(1002), &targets, 0.0));
    assert!(session.is_visible());
    assert!(t_switch.active_tab_changed);
    assert_eq!(session.active_tab(), Some((1, 102)));

    let _ = session.step(HoverPreviewStepInput::new(None, &targets, 200.0));
    assert!(
        !session.is_visible(),
        "leaving past 180ms grace dismisses card"
    );
    assert!(
        session.is_group_warm(1),
        "group 1 must remain warm within 300ms"
    );

    let _ = session.step(HoverPreviewStepInput::new(Some(1003), &targets, 0.0));
    assert!(
        session.is_visible(),
        "warm same-group re-entry must show immediately"
    );
    assert_eq!(session.active_tab(), Some((1, 103)));

    let _ = session.step(HoverPreviewStepInput::new(Some(1101), &targets, 0.0));
    assert!(
        !session.is_visible(),
        "different group must not inherit group 1 warmup"
    );
    let _ = session.step(HoverPreviewStepInput::new(Some(1101), &targets, 400.0));
    assert!(session.is_visible());
    assert_eq!(session.active_tab(), Some((2, 201)));

    let _ = session.step(HoverPreviewStepInput::new(None, &targets, 200.0));
    let _ = session.step(HoverPreviewStepInput::new(None, &targets, 320.0));
    assert!(!session.is_group_warm(2));
    let _ = session.step(HoverPreviewStepInput::new(Some(1101), &targets, 0.0));
    assert!(
        !session.is_visible(),
        "expired warmup must require full 400ms delay"
    );

    let _ = session.step(HoverPreviewStepInput::new(Some(1101), &targets, 400.0));
    assert!(session.is_visible());
    let t_drag = session
        .step(HoverPreviewStepInput::new(Some(1101), &targets, 16.0).with_preview_suppressed(true));
    assert!(!session.is_visible());
    assert!(t_drag.visibility_changed);

    let _ = session.step(HoverPreviewStepInput::new(Some(1101), &targets, 0.0));
    let _ = session.step(HoverPreviewStepInput::new(Some(1101), &targets, 400.0));
    assert!(session.is_visible());
    let _ = session.step(
        HoverPreviewStepInput::new(Some(1101), &targets, 16.0)
            .with_vertical_strip_expand_steady(false),
    );
    assert!(
        !session.is_visible(),
        "non-steady vertical tab strip expansion must suppress hover preview"
    );
}

#[test]
fn tab_hover_preview_card_tiers_and_l2_static_sdr_resolution() {
    let mut rt = AppRuntime::new(DummyApp, Vec2::new(640.0, 400.0));
    let pool = SnapshotCachePool::with_defaults();
    rt.attach_snapshot_cache_pool(pool);

    let sdr_rgba = [0x3B, 0x82, 0xF6, 0xFF].repeat(32 * 32);
    let sdr_handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(32, 32, true, sdr_rgba);
    rt.asset_hub_mut()
        .commit_external_texture_slot(sdr_handle, Ok(12));

    let resolved_l2 = rt.resolve_preview_source(SnapshotCacheKey::new(999), Some(sdr_handle));
    assert!(matches!(
        resolved_l2,
        ResolvedPreviewTexture::L2StaticSdrExternal(slot) if slot.slot == 12
    ));
    let media_l2 = resolve_tab_preview_media(resolved_l2, rt.asset_hub());
    assert_eq!(media_l2.effective_tier(), TabPreviewTier::L2StaticSdr);

    let resolved_l3 = rt.resolve_preview_source(SnapshotCacheKey::new(999), None);
    assert_eq!(resolved_l3, ResolvedPreviewTexture::L3MetadataFallback);
    let media_l3 = resolve_tab_preview_media(resolved_l3, rt.asset_hub());
    assert_eq!(
        media_l3.effective_tier(),
        TabPreviewTier::L3MetadataFallback
    );

    let mut text_engine = TextEngine::new();
    let mut glyph_cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut text_engine,
        cache: &mut glyph_cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: false,
    };
    let anchor = Rect::new(40.0, 12.0, 160.0, 32.0);
    let viewport = Rect::new(0.0, 0.0, 640.0, 400.0);

    let l1_desc = TabHoverPreviewCardDesc::new(anchor, viewport, "Active Tab")
        .with_placement(Placement::BottomStart)
        .with_subtitle("Live ROI Blit")
        .with_badge("L1")
        .with_icon(IconSource::fluent(FluentIcon::Documents))
        .with_media(TabPreviewMedia::warm_snapshot(7, [480, 300], true, false))
        .with_motion(OverlayMotionKind::PopupSlide)
        .with_reduced_motion(true);
    assert_eq!(l1_desc.resolved_motion().enter_duration_ms, 0);
    assert_eq!(l1_desc.resolved_motion().exit_duration_ms, 0);
    let (l1_out, l1_entry, l1_layout) =
        emit_tab_hover_preview_card(9001, 1001, &l1_desc, &mut text_ctx);
    assert_eq!(l1_layout.effective_tier, TabPreviewTier::L1WarmSnapshot);
    assert!(l1_layout.media_rect.is_some());
    assert!(l1_entry.bounds.width() > 0.0 && l1_entry.bounds.height() > 0.0);
    let l1_ov = l1_out
        .overlays
        .first()
        .expect("L1 card must emit OverlaySurface");
    assert!(
        l1_ov.surface_chrome.is_some(),
        "L1 card must use SurfaceChrome::overlay"
    );
    let l1_img = l1_ov
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image)
        .expect("L1 card overlay must emit PrimType::Image");
    let l1_payload = l1_ov
        .payloads
        .get(l1_img.extra_payload_idx as usize)
        .expect("L1 image payload");
    assert!(
        l1_payload.image_linear_source(),
        "L1 hardware sRGB snapshot must set IMAGE_FLAG_LINEAR_SOURCE"
    );
    let l1_mr = l1_layout.media_rect.expect("L1 media_rect");
    assert!(
        ((l1_mr.size.x / l1_mr.size.y) - (480.0 / 300.0)).abs() < 1e-3,
        "L1 preview media_rect must preserve 480x300 aspect ratio"
    );
    assert!(
        !l1_ov.primitives.iter().any(|p| {
            p.prim_type() != PrimType::Image
                && (p.local_pos[0] - l1_mr.origin.x).abs() < 0.5
                && (p.local_pos[1] - l1_mr.origin.y).abs() < 0.5
                && (p.size[0] - l1_mr.size.x).abs() < 0.5
                && (p.size[1] - l1_mr.size.y).abs() < 0.5
        }),
        "L1 preview media_rect must not emit inner stroke primitive"
    );

    let l2_desc =
        TabHoverPreviewCardDesc::new(anchor, viewport, "Static Media").with_media(media_l2);
    let (l2_out, _, l2_layout) = emit_tab_hover_preview_card(9002, 1002, &l2_desc, &mut text_ctx);
    assert_eq!(l2_layout.effective_tier, TabPreviewTier::L2StaticSdr);
    assert!(l2_layout.media_rect.is_some());
    let l2_ov = l2_out
        .overlays
        .first()
        .expect("L2 card must emit OverlaySurface");
    assert!(l2_ov.surface_chrome.is_some());
    let l2_img = l2_ov
        .primitives
        .iter()
        .find(|p| p.prim_type() == PrimType::Image)
        .expect("L2 card overlay must emit PrimType::Image");
    let l2_payload = l2_ov
        .payloads
        .get(l2_img.extra_payload_idx as usize)
        .expect("L2 image payload");
    assert!(
        !l2_payload.image_linear_source(),
        "L2 standard SDR external texture must keep linear_source=false"
    );

    let l3_desc = TabHoverPreviewCardDesc::new(anchor, viewport, "Cold Tab")
        .with_subtitle("Metadata only")
        .with_badge("Cold")
        .with_icon(IconSource::fluent(FluentIcon::Documents))
        .with_media(media_l3);
    let (l3_out, _, l3_layout) = emit_tab_hover_preview_card(9003, 1003, &l3_desc, &mut text_ctx);
    assert_eq!(l3_layout.effective_tier, TabPreviewTier::L3MetadataFallback);
    assert!(l3_layout.media_rect.is_none());
    let l3_ov = l3_out
        .overlays
        .first()
        .expect("L3 card must emit OverlaySurface");
    assert!(l3_ov.surface_chrome.is_some());
    assert!(
        !l3_ov
            .primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Image),
        "L3 metadata card must not emit image placeholder"
    );
}

#[derive(Default)]
struct DragProxyColorState {
    drag_handle: Option<ExternalTextureHandle>,
}

struct DragProxyColorApp;

impl Application for DragProxyColorApp {
    type State = DragProxyColorState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            0x1905_3001,
            RawNodeDesc::container()
                .row()
                .size(400.0, 200.0)
                .padding(Edges::all(16.0))
                .gap(16.0),
            |ui| {
                ui.container(
                    0x1905_3002,
                    RawNodeDesc::container()
                        .size(160.0, 120.0)
                        .fill(u32::from(Token::ACCENT.raw())),
                    |_| {},
                );
                if let Some(handle) = state.drag_handle {
                    let desc = ExternalTextureDesc::sharp(
                        handle,
                        Vec2::new(160.0, 120.0),
                        ObjectFit::Fill,
                    );
                    ui.image_external_with(0x1905_3003, desc);
                }
            },
        );
    }
}

#[test]
fn drag_proxy_capture_element_snapshot_end_to_end_color_fidelity() {
    let mut harness = match OffscreenTestHarness::try_new(DragProxyColorApp, 400, 200) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    let frame1 = harness
        .render_frame(1.0 / 60.0)
        .expect("render source frame");
    let expected_accent = frame1.pixel(96, 76);

    let drag_tex = {
        let (rt, renderer_opt) = harness.runtime_and_renderer_mut();
        rt.rasterize_drag_snapshot_offscreen(
            renderer_opt.expect("renderer"),
            0x1905_3002,
            &[],
            1,
            &DragSnapshotCompositeConfig::default(),
            1.0,
        )
        .expect("rasterize_drag_snapshot_offscreen")
        .expect("element snapshot must exist")
    };
    let handle = harness
        .runtime_mut()
        .asset_hub_mut()
        .bind_shared_snapshot_texture(drag_tex);
    assert!(
        harness
            .runtime()
            .asset_hub()
            .external_texture_is_hardware_srgb(handle),
        "DragProxy SharedSnapshotTexture must be marked hardware_srgb globally in AssetHub"
    );

    harness.runtime_mut().state_mut().drag_handle = Some(handle);
    let frame2 = harness.render_frame(1.0 / 60.0).expect("render drag proxy");
    let proxy_px = frame2.pixel(272, 76);
    assert_rgb_within(
        proxy_px,
        [expected_accent[0], expected_accent[1], expected_accent[2]],
        2,
        "DragProxy capture_element_snapshot color fidelity",
    );
}

#[test]
fn purge_epoch_mismatch_retires_in_flight_roi_texture_via_deferred_queue() {
    let mut harness = match OffscreenTestHarness::try_new(DeviceLostPreviewApp, 480, 240) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    let pool = SnapshotCachePool::with_defaults();
    let key = SnapshotCacheKey::new(99);
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());

    let env = SnapshotEnvironment::from_window_metrics(1, 1.0, [480.0, 240.0], pool.device_epoch());
    let stale_purge_epoch = pool.purge_epoch();
    harness
        .runtime_mut()
        .request_post_frame_roi_capture(PostFrameRoiCaptureTicket {
            key,
            content_revision: 1,
            request: PostFrameRoiCaptureRequest::from_physical_rect([16, 16, 200, 160], 1.0),
            env,
            purge_epoch: stale_purge_epoch,
            scheduled_at_ms: 100.0,
        });

    let _ = pool.purge_all();
    assert_ne!(pool.purge_epoch(), stale_purge_epoch);

    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render frame with mismatched purge_epoch");

    assert_eq!(
        pool.used_slots(),
        0,
        "mismatched purge_epoch capture must not be inserted into pool"
    );
    {
        let (_, renderer_opt) = harness.runtime_and_renderer_mut();
        let retired = renderer_opt.expect("renderer").retired_snapshot_count();
        assert!(
            retired >= 1,
            "in-flight ROI texture on purge_epoch mismatch must enter DeferredDestroyQueue, got {retired}"
        );
    }

    for _ in 0..4 {
        let _ = harness.render_frame(1.0 / 60.0).expect("drain frame");
    }
    let (_, renderer_opt) = harness.runtime_and_renderer_mut();
    assert_eq!(
        renderer_opt.expect("renderer").retired_snapshot_count(),
        0,
        "DeferredDestroyQueue must drain after subsequent frames"
    );
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LivePreviewContentPhase {
    ContentA,
    ContentC,
    ContentB,
}

struct ManagedLivePreviewState {
    phase: LivePreviewContentPhase,
    dialog_open: bool,
    l1_handle: Option<ExternalTextureHandle>,
}

impl Default for ManagedLivePreviewState {
    fn default() -> Self {
        Self {
            phase: LivePreviewContentPhase::ContentA,
            dialog_open: false,
            l1_handle: None,
        }
    }
}

struct ManagedLivePreviewApp;

impl Application for ManagedLivePreviewApp {
    type State = ManagedLivePreviewState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let content_token = match state.phase {
            LivePreviewContentPhase::ContentA => Token::SUCCESS,
            LivePreviewContentPhase::ContentC => Token::WARNING,
            LivePreviewContentPhase::ContentB => Token::ACCENT,
        };
        ui.container(
            0x2008_1001,
            RawNodeDesc::container()
                .row()
                .size(480.0, 240.0)
                .fill(u32::from(Token::SURFACE.raw()))
                .padding(Edges::all(16.0))
                .gap(16.0),
            |ui| {
                ui.container(
                    0x2008_1002,
                    RawNodeDesc::container()
                        .size(200.0, 160.0)
                        .fill(u32::from(content_token.raw())),
                    |_| {},
                );
                ui.container(
                    0x2008_1003,
                    RawNodeDesc::container()
                        .size(200.0, 160.0)
                        .fill(u32::from(Token::SURFACE_RAISED.raw())),
                    |ui| {
                        if let Some(handle) = state.l1_handle {
                            let desc = ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(200.0, 160.0),
                                ObjectFit::Fill,
                            )
                            .with_filter(ExternalTextureFilter::Bilinear);
                            ui.image_external_with(0x2008_1004, desc);
                        }
                    },
                );
                if state.dialog_open {
                    ui.container(
                        0x2008_1005,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 16.0, 200.0, 160.0)
                            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                                unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF.saturating_add(500),
                            )))
                            .fill(u32::from(Token::ERROR.raw())),
                        |_| {},
                    );
                }
            },
        );
    }
}

#[test]
fn managed_live_preview_dialog_close_trailing_edge_and_zero_self_excitation() {
    let mut harness = match OffscreenTestHarness::try_new(ManagedLivePreviewApp, 480, 240) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    let pool = SnapshotCachePool::with_defaults();
    let key = SnapshotCacheKey::new(2008);
    let roi = [16.0, 16.0, 200.0, 160.0];
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());
    harness
        .runtime_mut()
        .set_active_preview_capture_target(Some(
            ActivePreviewCaptureTarget::new(key, roi).with_hovering_active_tab(true),
        ));

    let frame_a = harness.render_frame(0.0).expect("render content A frame");
    let color_a = frame_a.pixel(116, 96);
    assert_eq!(
        pool.used_slots(),
        1,
        "first frame must capture immediately at 0ms"
    );
    assert_eq!(
        harness.runtime().active_preview_next_deadline_ms(),
        None,
        "steady state after capture must stop timer"
    );
    assert!(
        !harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture()
    );

    let handle = match harness.runtime_mut().resolve_preview_source(key, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for content A, got {other:?}"),
    };
    harness.runtime_mut().state_mut().l1_handle = Some(handle);
    harness.runtime_mut().invalidate();
    let frame_a_preview = harness.render_frame(0.050).expect("render A preview");
    assert_rgb_within(
        frame_a_preview.pixel(332, 96),
        [color_a[0], color_a[1], color_a[2]],
        3,
        "initial L1 preview must match content A",
    );
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        0,
        "binding L1 preview outside ROI must not self-trigger recapture"
    );

    harness.runtime_mut().state_mut().dialog_open = true;
    harness.runtime_mut().invalidate();
    let frame_dialog = harness.render_frame(0.050).expect("render dialog open");
    let dialog_px = frame_dialog.pixel(116, 96);
    assert_ne!(
        [dialog_px[0], dialog_px[1], dialog_px[2]],
        [color_a[0], color_a[1], color_a[2]],
        "main frame ROI center must show open modal dialog"
    );
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        0,
        "opening modal overlay (z >= 1000) must not trigger recapture"
    );
    assert_eq!(harness.runtime().active_preview_next_deadline_ms(), None);

    harness.runtime_mut().state_mut().phase = LivePreviewContentPhase::ContentC;
    harness.runtime_mut().invalidate_paint();
    let _ = harness.render_frame(0.050).expect("render content C");
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        1,
        "content C after idle must capture immediately"
    );

    harness.runtime_mut().state_mut().dialog_open = false;
    harness.runtime_mut().state_mut().phase = LivePreviewContentPhase::ContentB;
    harness.runtime_mut().invalidate();
    let frame_b_throttled = harness
        .render_frame(0.010)
        .expect("render throttled content B");
    let color_b = frame_b_throttled.pixel(116, 96);
    assert_ne!(
        [color_b[0], color_b[1], color_b[2]],
        [color_a[0], color_a[1], color_a[2]],
        "content B color must differ from content A"
    );
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        1,
        "within 33ms throttle window capture must be deferred to trailing edge"
    );
    assert!(
        harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture(),
        "throttled real content change must arm pending_trailing_capture"
    );
    let trailing_deadline = harness
        .runtime()
        .active_preview_next_deadline_ms()
        .expect("throttled change must expose next_deadline_ms()");
    assert!(
        harness.runtime().next_wake_in().is_some(),
        "AppRuntime::next_wake_in() must surface trailing-edge wakeup"
    );
    assert!(trailing_deadline > 0.0);

    let wake_dt = harness
        .runtime()
        .next_wake_in()
        .expect("trailing wake duration")
        .as_secs_f32()
        + 0.002;
    let _ = harness.render_frame(wake_dt).expect("render trailing edge");
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        2,
        "trailing-edge wakeup must capture final content B"
    );
    assert!(
        !harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture(),
        "pending_trailing_capture must clear once trailing frame is committed"
    );
    assert_eq!(
        harness.runtime().active_preview_next_deadline_ms(),
        None,
        "timer must stop immediately after trailing-edge convergence"
    );

    let frame_b_preview = harness
        .render_frame(0.016)
        .expect("render converged B preview");
    assert_rgb_within(
        frame_b_preview.pixel(332, 96),
        [color_b[0], color_b[1], color_b[2]],
        3,
        "converged L1 preview must strictly match content B",
    );

    for _ in 0..5 {
        let _ = harness.runtime_mut().sync_snapshot_cache_pool();
        harness.runtime_mut().invalidate_paint();
        let _ = harness.render_frame(0.050).expect("render steady frame");
    }
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        2,
        "steady state and pure PAINT redraws must not self-excite recapture"
    );
    assert_eq!(harness.runtime().active_preview_next_deadline_ms(), None);

    let _ = pool.purge_all();
    let _ = harness
        .render_frame(0.016)
        .expect("render post-purge frame");
    assert_eq!(pool.used_bytes(), 0);
    assert_eq!(pool.used_slots(), 0);
    let (_, renderer_opt) = harness.runtime_and_renderer_mut();
    assert_eq!(
        renderer_opt
            .expect("renderer")
            .snapshot_recycle_and_scratch_bytes(),
        0,
        "purge_all() must zero renderer recycle pool and scratch within 1 frame"
    );
}

#[test]
fn c1_c2_short_circuit_gate_trailing_capture_redraw_and_idle_purge() {
    use unbound_app::{PresentShortCircuitInput, should_short_circuit_identical_present};

    let mut harness = match OffscreenTestHarness::try_new(ManagedLivePreviewApp, 480, 240) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };
    let pool = SnapshotCachePool::with_defaults();
    let key = SnapshotCacheKey::new(201_401);
    let roi = [16.0, 16.0, 200.0, 160.0];
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());
    harness
        .runtime_mut()
        .set_active_preview_capture_target(Some(
            ActivePreviewCaptureTarget::new(key, roi).with_hovering_active_tab(true),
        ));

    let identical_base = PresentShortCircuitInput {
        diff_identical: true,
        first_frame_presented: true,
        swapchain_recreated_or_dirty: false,
        frame_dropped: false,
        aux_changed: false,
        theme_changed: false,
        blur_backfilled: false,
        has_gpu_resource_or_atlas_ops: false,
        has_pending_window_transition_or_splash: false,
        has_pending_render_capture: false,
        has_active_live_motion: false,
    };

    let _ = harness.render_frame(0.016).expect("render initial frame");
    assert!(
        !harness.runtime().has_pending_post_frame_roi_capture_work(),
        "steady frame after initial capture must allow identical-present short-circuit"
    );
    assert!(should_short_circuit_identical_present(
        PresentShortCircuitInput {
            has_pending_render_capture: harness.runtime().has_pending_post_frame_roi_capture_work(),
            ..identical_base
        }
    ));

    assert!(
        harness
            .runtime()
            .should_request_redraw_after_snapshot_commit(key),
        "hovering active tab must request redraw after snapshot commit"
    );
    assert!(
        !harness
            .runtime()
            .should_request_redraw_after_snapshot_commit(SnapshotCacheKey::new(999_999)),
        "unbound non-hovered key must not trigger spurious redraw"
    );

    harness.runtime_mut().state_mut().phase = LivePreviewContentPhase::ContentB;
    harness.runtime_mut().invalidate_paint();
    let _ = harness.render_frame(0.010).expect("render throttled B");
    assert!(
        harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture()
    );
    assert!(
        !harness.runtime().has_pending_post_frame_roi_capture_work(),
        "before trailing deadline expires, identical frames may short-circuit"
    );

    let wake_dt = harness
        .runtime()
        .next_wake_in()
        .expect("trailing wake duration")
        .as_secs_f32()
        + 0.005;
    let _ = harness.runtime_mut().tick(wake_dt);
    assert!(
        harness.runtime().has_pending_post_frame_roi_capture_work(),
        "once trailing deadline expires, identical-present short-circuit MUST be blocked"
    );
    assert!(!should_short_circuit_identical_present(
        PresentShortCircuitInput {
            has_pending_render_capture: harness.runtime().has_pending_post_frame_roi_capture_work(),
            ..identical_base
        }
    ));

    let _ = harness.render_frame(0.001).expect("render trailing frame");
    assert_eq!(pool.stats().total_in_place_overwrites, 1);
    assert_eq!(harness.runtime().active_preview_next_deadline_ms(), None);
    assert!(!harness.runtime().has_pending_post_frame_roi_capture_work());

    let _ = pool.purge_all();
    {
        let (runtime, renderer_opt) = harness.runtime_and_renderer_mut();
        let renderer = renderer_opt.expect("renderer");
        runtime.maintain_snapshot_cache_pool_before_present(renderer);
        assert_eq!(
            renderer.snapshot_recycle_and_scratch_bytes(),
            0,
            "idle-frame maintain_snapshot_cache_pool_before_present must zero recycle pool immediately"
        );
        assert!(
            !runtime.has_pending_post_frame_roi_capture_work(),
            "purge frame must suppress immediate auto-recapture"
        );
    }
}

#[test]
fn m1_multi_window_purge_all_delayed_unwrap_never_resurrects_recycle_pool() {
    let mut harness = match OffscreenTestHarness::try_new(ManagedLivePreviewApp, 480, 240) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };
    let pool = SnapshotCachePool::with_defaults();
    let key = SnapshotCacheKey::new(201_402);
    let roi = [16.0, 16.0, 200.0, 160.0];
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());
    harness
        .runtime_mut()
        .set_active_preview_capture_target(Some(
            ActivePreviewCaptureTarget::new(key, roi).with_hovering_active_tab(true),
        ));

    let _ = harness.render_frame(0.016).expect("initial capture");
    let peer_window_hold = pool.peek(key).expect("snapshot in pool").texture;

    let _ = pool.purge_all();
    {
        let (_, renderer_opt) = harness.runtime_and_renderer_mut();
        let renderer = renderer_opt.expect("renderer");
        renderer.purge_snapshot_recycle_pool();
        drop(peer_window_hold);
        pool.flush_retired_to_renderer(renderer);
    }

    harness
        .runtime_mut()
        .set_active_preview_capture_target(None);
    for _ in 0..4 {
        let _ = harness.render_frame(0.016).expect("advance fence frames");
    }
    let (_, renderer_opt) = harness.runtime_and_renderer_mut();
    assert_eq!(
        renderer_opt
            .expect("renderer")
            .snapshot_recycle_pool_bytes(),
        0,
        "textures retired by purge_all() must never resurrect into RecycledSnapshotPool"
    );
}

#[test]
fn tab_hover_preview_card_topmost_z_interactive_bridge_and_roi_cutoff_regression() {
    use unbound_abi::LayerTier;
    use unbound_widgets::overlay::OverlayKind;
    use unbound_widgets::{ButtonDesc, TooltipDesc};

    const ROOT_KEY: u64 = 0x2114_0000;
    const TAB_WRAP_KEY: u64 = 0x2114_0001;
    const TAB_KEY: u64 = 0x2114_0002;
    const DRAWER_LOW_KEY: u64 = 0x2114_0003;
    const DRAWER_HIGH_KEY: u64 = 0x2114_0004;
    const PREVIEW_KEY: u64 = 0x2114_0005;
    const PREVIEW_INNER_KEY: u64 = 0x2114_0006;

    struct TabPreviewZOrderApp {
        anchor: Rect,
        viewport: Rect,
    }

    impl Application for TabPreviewZOrderApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = TabHoverPreviewCardDesc::new(self.anchor, self.viewport, "Document.pdf")
                .with_subtitle("Page 1 / 24")
                .with_badge("PDF");

            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(800.0, 600.0),
                |root| {
                    root.container(
                        TAB_WRAP_KEY,
                        RawNodeDesc::container().absolute().bounds(
                            self.anchor.origin.x,
                            self.anchor.origin.y,
                            self.anchor.size.x,
                            self.anchor.size.y,
                        ),
                        |c| {
                            c.button(TAB_KEY, ButtonDesc::label("Document.pdf"));
                        },
                    );
                    root.container(
                        DRAWER_LOW_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 48.0, 260.0, 320.0)
                            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                                1_170,
                            ))),
                        |_| {},
                    );
                    root.container(
                        DRAWER_HIGH_KEY,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 48.0, 260.0, 320.0)
                            .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(
                                5_000,
                            ))),
                        |_| {},
                    );
                },
            );

            ui.tooltip_for(
                TAB_KEY,
                TooltipDesc::labeled(Rect::new(0.0, 0.0, 0.0, 0.0), self.viewport, "Close tab"),
            );

            let entry = desc.overlay_entry(PREVIEW_KEY, TAB_KEY);
            let entry_bounds = entry.bounds;
            assert_eq!(entry.kind, OverlayKind::HoverPreview);
            ui.overlay_layer(PREVIEW_KEY, entry, |ov| {
                ov.button(
                    PREVIEW_INNER_KEY,
                    ButtonDesc::new(
                        Rect::new(0.0, 0.0, entry_bounds.width(), entry_bounds.height()),
                        "Preview Card",
                    ),
                );
            });
        }
    }

    let anchor = Rect::new(40.0, 10.0, 160.0, 32.0);
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut rt = AppRuntime::new(
        TabPreviewZOrderApp { anchor, viewport },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    let tab_center = anchor.center();
    rt.pointer_move(tab_center);
    let _ = rt.tick_with_clock(0.1, 0.50);
    let _ = rt.frame(0.016);
    assert_eq!(rt.active_managed_tooltip(), Some(TAB_KEY));

    let preview_entry = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == PREVIEW_KEY)
        .expect("TabHoverPreviewCard overlay entry must be mounted");
    assert_eq!(preview_entry.kind, OverlayKind::HoverPreview);

    let preview_node_id = rt
        .world()
        .find_key(PREVIEW_KEY)
        .expect("preview overlay node must exist");
    let preview_z = rt
        .world()
        .get(preview_node_id)
        .expect("preview overlay node data")
        .desc
        .z_index;
    let tooltip_entry = rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.kind == OverlayKind::Tooltip)
        .expect("managed tooltip entry must be mounted");
    let tooltip_node_id = rt
        .world()
        .find_key(tooltip_entry.node)
        .expect("tooltip overlay node must exist");
    let tooltip_z = rt
        .world()
        .get(tooltip_node_id)
        .expect("tooltip overlay node data")
        .desc
        .z_index;

    let drawer_low_z = rt
        .world()
        .get(
            rt.world()
                .find_key(DRAWER_LOW_KEY)
                .expect("drawer low node"),
        )
        .expect("drawer low data")
        .desc
        .z_index;
    let drawer_high_z = rt
        .world()
        .get(
            rt.world()
                .find_key(DRAWER_HIGH_KEY)
                .expect("drawer high node"),
        )
        .expect("drawer high data")
        .desc
        .z_index;
    assert_eq!(drawer_low_z, 1_170);
    assert_eq!(drawer_high_z, 5_000);
    assert_eq!(preview_z, i32::from(LayerTier::GLOBAL_ISLAND_BASE));
    assert!(
        preview_z > drawer_low_z && preview_z > drawer_high_z,
        "TabHoverPreviewCard(z={preview_z}) must strictly sit above high-priority WindowOverlay ({drawer_low_z} / {drawer_high_z})"
    );
    assert!(
        tooltip_z >= i32::from(LayerTier::TOP_MOST_TOOLTIP_BASE),
        "Tooltip(z={tooltip_z}) must sit in TopMost high subband (>= 62_000)"
    );
    assert!(
        tooltip_z > preview_z,
        "Tooltip(z={tooltip_z}) must strictly sit above TabHoverPreviewCard(z={preview_z})"
    );

    let preview_center = preview_entry.bounds.center();
    rt.pointer_move(preview_center);
    let _ = rt.frame(0.032);
    assert!(
        rt.context().is_hovered_in_subtree(PREVIEW_KEY)
            || rt.context().is_hovered(PREVIEW_INNER_KEY),
        "pointer inside TabHoverPreviewCard must hit preview node for Interactive Bridge"
    );
    let mut text_engine = TextEngine::new();
    let mut glyph_cache = GlyphCache::new();
    let mut text_ctx = TextCtx {
        engine: &mut text_engine,
        cache: &mut glyph_cache,
        atlas_clock: 1,
        raster_scale: 1.0,
        caret_blink_visible: false,
    };
    let card_desc = TabHoverPreviewCardDesc::new(anchor, viewport, "Document.pdf");
    let (card_out, card_entry, _) =
        emit_tab_hover_preview_card(PREVIEW_KEY, TAB_KEY, &card_desc, &mut text_ctx);
    assert_eq!(card_entry.kind, OverlayKind::HoverPreview);
    assert_eq!(card_out.overlays[0].kind, OverlayKind::HoverPreview);
    assert!(
        card_out.overlays[0]
            .hits
            .iter()
            .any(|h| h.node == PREVIEW_KEY)
    );

    assert_eq!(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF, 1_000);
    assert!(
        preview_z >= i32::from(unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF),
        "HoverPreview(z={preview_z}) must remain >= DEFAULT_PRE_OVERLAY_Z_CUTOFF(1_000) so pre-overlay ROI capture excludes it"
    );
}

#[test]
fn multi_target_split_live_preview_pre_overlay_z_isolation_and_paint_only_redraw() {
    struct SplitLivePreviewApp;

    #[derive(Default)]
    struct SplitLivePreviewState {
        left_alt: bool,
        left_width: f32,
        hover_card_visible: bool,
        l1_left_handle: Option<unbound_app::ExternalTextureHandle>,
        l1_right_handle: Option<unbound_app::ExternalTextureHandle>,
    }

    impl Application for SplitLivePreviewApp {
        type State = SplitLivePreviewState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Self::State::default()
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let left_w = if state.left_width > 0.0 {
                state.left_width
            } else {
                180.0
            };
            let left_fill = if state.left_alt {
                u32::from(Token::SUCCESS.raw())
            } else {
                u32::from(Token::ACCENT.raw())
            };
            let right_fill = u32::from(Token::ERROR.raw());
            ui.container(
                0x2301_1000,
                RawNodeDesc::container().size(560.0, 240.0),
                |root| {
                    root.container(
                        0x2301_1001,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 16.0, left_w, 160.0)
                            .fill(left_fill),
                        |_| {},
                    );
                    root.container(
                        0x2301_1002,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(212.0, 16.0, 180.0, 160.0)
                            .fill(right_fill),
                        |_| {},
                    );
                    if let Some(h) = state.l1_left_handle {
                        root.container(
                            0x2301_1003,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(410.0, 16.0, 130.0, 72.0),
                            |ui| {
                                let desc = ExternalTextureDesc::sharp(
                                    h,
                                    Vec2::new(130.0, 72.0),
                                    ObjectFit::Fill,
                                )
                                .with_filter(ExternalTextureFilter::Bilinear);
                                ui.image_external_with(0x2301_1013, desc);
                            },
                        );
                    }
                    if let Some(h) = state.l1_right_handle {
                        root.container(
                            0x2301_1004,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(410.0, 104.0, 130.0, 72.0),
                            |ui| {
                                let desc = ExternalTextureDesc::sharp(
                                    h,
                                    Vec2::new(130.0, 72.0),
                                    ObjectFit::Fill,
                                )
                                .with_filter(ExternalTextureFilter::Bilinear);
                                ui.image_external_with(0x2301_1014, desc);
                            },
                        );
                    }
                    if state.hover_card_visible {
                        let card_desc = TabHoverPreviewCardDesc::new(
                            Rect::new(16.0, 0.0, 100.0, 24.0),
                            Rect::new(0.0, 0.0, 560.0, 240.0),
                            "SplitTab",
                        );
                        let overlay_entry = card_desc.overlay_entry(0x2301_1005, 0x2301_1001);
                        assert_eq!(
                            overlay_entry.kind,
                            unbound_widgets::overlay::OverlayKind::HoverPreview
                        );
                        let card_z = unbound_abi::LayerTier::TOP_MOST_BASE;
                        assert!(
                            card_z >= unbound_gpu::DEFAULT_PRE_OVERLAY_Z_CUTOFF,
                            "hover preview card z={card_z} must remain >= DEFAULT_PRE_OVERLAY_Z_CUTOFF"
                        );
                        root.container(
                            0x2301_1005,
                            RawNodeDesc::container()
                                .absolute()
                                .bounds(16.0, 16.0, 180.0, 160.0)
                                .z_index(unbound_abi::LayerDepth::from_packed(unbound_abi::PackedZ(card_z)))
                                .fill(u32::from(Token::SURFACE_RAISED.raw())),
                            |_| {},
                        );
                    }
                },
            );
        }
    }

    let mut harness = match OffscreenTestHarness::try_new(SplitLivePreviewApp, 560, 240) {
        Ok(h) => h,
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    let pool = SnapshotCachePool::with_defaults();
    let key_left = SnapshotCacheKey::new(230_101);
    let key_right = SnapshotCacheKey::new(230_102);
    let roi_left = [16.0, 16.0, 180.0, 160.0];
    let roi_right = [212.0, 16.0, 180.0, 160.0];

    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());
    harness.runtime_mut().set_active_preview_capture_targets([
        ActivePreviewCaptureTarget::new(key_left, roi_left).with_hovering_active_tab(false),
        ActivePreviewCaptureTarget::new(key_right, roi_right).with_hovering_active_tab(true),
    ]);

    let frame1 = harness.render_frame(0.0).expect("render split frame 1");
    let left_color_0 = frame1.pixel(100, 96);
    let right_color_0 = frame1.pixel(300, 96);
    assert_eq!(
        pool.used_slots(),
        1,
        "frame 1 must capture at most 1 split pane"
    );
    assert!(
        pool.peek(key_right).is_some(),
        "hovered right pane must win frame 1"
    );
    assert!(
        pool.peek(key_left).is_none(),
        "non-hovered left pane must wait for frame 2"
    );
    assert!(
        harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture_for_key(key_left),
        "deferred left pane must arm independent trailing deadline"
    );
    assert!(harness.runtime().next_wake_in().is_some());

    let _ = harness.render_frame(0.016).expect("render split frame 2");
    assert_eq!(
        pool.used_slots(),
        2,
        "frame 2 must converge second split pane"
    );
    assert!(pool.peek(key_left).is_some());
    assert_eq!(harness.runtime().active_preview_next_deadline_ms(), None);
    assert!(!harness.runtime().has_pending_post_frame_roi_capture_work());

    let h_left = match harness.runtime_mut().resolve_preview_source(key_left, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for left pane, got {other:?}"),
    };
    let h_right = match harness
        .runtime_mut()
        .resolve_preview_source(key_right, None)
    {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for right pane, got {other:?}"),
    };
    harness.runtime_mut().state_mut().l1_left_handle = Some(h_left);
    harness.runtime_mut().state_mut().l1_right_handle = Some(h_right);
    harness.runtime_mut().state_mut().hover_card_visible = true;
    harness.runtime_mut().invalidate();
    let frame_preview = harness.render_frame(0.050).expect("render split previews");
    assert_rgb_within(
        frame_preview.pixel(475, 52),
        [left_color_0[0], left_color_0[1], left_color_0[2]],
        3,
        "left split L1 preview must match pre-overlay left pane content",
    );
    assert_rgb_within(
        frame_preview.pixel(475, 140),
        [right_color_0[0], right_color_0[1], right_color_0[2]],
        3,
        "right split L1 preview must match pre-overlay right pane content",
    );
    assert!(
        harness
            .runtime()
            .should_request_redraw_after_snapshot_commit(key_right),
        "hovered target in multi-target set must request paint redraw after commit"
    );
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        0,
        "opening hover preview card (z >= 1000) and binding previews must not self-excite recapture"
    );
    for _ in 0..3 {
        let _ = harness.runtime_mut().sync_snapshot_cache_pool();
        harness.runtime_mut().invalidate_paint();
        let _ = harness
            .render_frame(0.050)
            .expect("render steady paint frame");
    }
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        0,
        "pure PAINT redraws after commit must never self-excite recapture"
    );

    harness.runtime_mut().state_mut().left_width = 140.0;
    harness.runtime_mut().set_active_preview_capture_targets([
        ActivePreviewCaptureTarget::new(key_left, [16.0, 16.0, 140.0, 160.0])
            .with_hovering_active_tab(false),
        ActivePreviewCaptureTarget::new(key_right, roi_right).with_hovering_active_tab(true),
    ]);
    harness.runtime_mut().invalidate();
    let _ = harness
        .render_frame(0.120)
        .expect("render split resize frame");
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        1,
        "split ROI resize must trigger recapture even when full window viewport is unchanged"
    );

    harness.runtime_mut().state_mut().left_alt = true;
    harness.runtime_mut().invalidate_paint();
    let _ = harness
        .render_frame(0.010)
        .expect("render throttled left change");
    assert!(
        harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture_for_key(key_left)
    );
    harness
        .runtime_mut()
        .set_active_preview_capture_targets([ActivePreviewCaptureTarget::new(
            key_right, roi_right,
        )
        .with_hovering_active_tab(true)]);
    assert!(
        !harness
            .runtime()
            .active_preview_capture_scheduler()
            .pending_trailing_capture()
    );
    assert_eq!(harness.runtime().active_preview_next_deadline_ms(), None);
}

#[test]
fn tick_tab_switch_does_not_overwrite_previous_tab_snapshot_with_new_tab() {
    struct TickSwitchTabApp;

    struct TickSwitchTabState {
        active_tab: u8,
        pending_switch_to: Option<u8>,
        preview_a_handle: Option<unbound_app::ExternalTextureHandle>,
        preview_b_handle: Option<unbound_app::ExternalTextureHandle>,
        show_previews: bool,
    }

    impl Application for TickSwitchTabApp {
        type State = TickSwitchTabState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Self::State {
                active_tab: 0,
                pending_switch_to: None,
                preview_a_handle: None,
                preview_b_handle: None,
                show_previews: false,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if matches!(event, AppEvent::Tick { .. })
                && let Some(next_tab) = state.pending_switch_to.take()
            {
                state.active_tab = next_tab;
                return EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let fill = if state.active_tab == 0 {
                u32::from(Token::ACCENT.raw())
            } else {
                u32::from(Token::SUCCESS.raw())
            };
            ui.container(
                0x2354_0100,
                RawNodeDesc::container().size(560.0, 240.0),
                |root| {
                    root.container(
                        0x2354_0101,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 16.0, 280.0, 180.0)
                            .fill(fill),
                        |_| {},
                    );
                    if state.show_previews {
                        if let Some(h_a) = state.preview_a_handle {
                            root.container(
                                0x2354_0110,
                                RawNodeDesc::container()
                                    .absolute()
                                    .bounds(320.0, 16.0, 180.0, 80.0),
                                |ui| {
                                    let desc = ExternalTextureDesc::sharp(
                                        h_a,
                                        Vec2::new(180.0, 80.0),
                                        ObjectFit::Fill,
                                    )
                                    .with_filter(ExternalTextureFilter::Bilinear);
                                    ui.image_external_with(0x2354_0112, desc);
                                },
                            );
                        }
                        if let Some(h_b) = state.preview_b_handle {
                            root.container(
                                0x2354_0111,
                                RawNodeDesc::container()
                                    .absolute()
                                    .bounds(320.0, 112.0, 180.0, 80.0),
                                |ui| {
                                    let desc = ExternalTextureDesc::sharp(
                                        h_b,
                                        Vec2::new(180.0, 80.0),
                                        ObjectFit::Fill,
                                    )
                                    .with_filter(ExternalTextureFilter::Bilinear);
                                    ui.image_external_with(0x2354_0113, desc);
                                },
                            );
                        }
                    }
                },
            );
        }
    }

    let pool = SnapshotCachePool::with_defaults();
    let key_a = SnapshotCacheKey::new(0x2354_0001);
    let key_b = SnapshotCacheKey::new(0x2354_0002);
    let roi = [16.0, 16.0, 280.0, 180.0];

    let mut harness = match OffscreenTestHarness::try_new(TickSwitchTabApp, 560, 240) {
        Ok(h) => h.with_on_before_render(move |rt| {
            let active_key = if rt.state().active_tab == 0 {
                key_a
            } else {
                key_b
            };
            rt.set_active_preview_capture_targets([ActivePreviewCaptureTarget::new(
                active_key, roi,
            )]);
        }),
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());

    let frame_a = harness.render_frame(0.0).expect("render tab A frame");
    let color_a = frame_a.pixel(140, 100);
    let entry_a_before = pool.peek(key_a).expect("tab A snapshot must be captured");
    let rev_a_before = entry_a_before.content_revision;
    assert!(pool.peek(key_b).is_none());

    harness.runtime_mut().state_mut().pending_switch_to = Some(1);
    let frame_switch = harness
        .render_frame(0.016)
        .expect("render tick-switch frame");
    let color_b = frame_switch.pixel(140, 100);
    assert_ne!(
        [color_a[0], color_a[1], color_a[2]],
        [color_b[0], color_b[1], color_b[2]],
        "tab A and tab B must render distinct colors"
    );
    let entry_a_after_switch = pool.peek(key_a).expect("tab A snapshot must remain intact");
    assert_eq!(
        entry_a_after_switch.content_revision, rev_a_before,
        "switching tab during Tick must NOT overwrite previous tab A snapshot with tab B content"
    );
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        0,
        "stale target on tick-switch frame must not overwrite tab A in place"
    );

    let _ = harness
        .render_frame(0.016)
        .expect("render post-switch frame to capture tab B");
    assert!(
        pool.peek(key_b).is_some(),
        "tab B snapshot must be captured on the follow-up frame"
    );
    assert_eq!(
        pool.stats().total_in_place_overwrites,
        0,
        "tab A must still never have been overwritten"
    );

    let h_a = match harness.runtime_mut().resolve_preview_source(key_a, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for tab A, got {other:?}"),
    };
    let h_b = match harness.runtime_mut().resolve_preview_source(key_b, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for tab B, got {other:?}"),
    };
    harness.runtime_mut().state_mut().preview_a_handle = Some(h_a);
    harness.runtime_mut().state_mut().preview_b_handle = Some(h_b);
    harness.runtime_mut().state_mut().show_previews = true;
    harness.runtime_mut().invalidate();
    let frame_verify = harness
        .render_frame(0.016)
        .expect("render both tab previews");
    assert_rgb_within(
        frame_verify.pixel(410, 56),
        [color_a[0], color_a[1], color_a[2]],
        3,
        "inactive tab A L1 preview must still match tab A color, not tab B",
    );
    assert_rgb_within(
        frame_verify.pixel(410, 152),
        [color_b[0], color_b[1], color_b[2]],
        3,
        "active tab B L1 preview must match tab B color",
    );
}

#[test]
fn content_transition_fade_in_does_not_capture_mid_transition_blank_frame() {
    use unbound_app::{ContentPageSpec, ContentTransitionHostDesc, MotionPolicy, TransitionMode};

    struct TransitionTabApp;

    struct TransitionTabState {
        active_page: u64,
        preview_a_handle: Option<unbound_app::ExternalTextureHandle>,
        preview_b_handle: Option<unbound_app::ExternalTextureHandle>,
        show_previews: bool,
    }

    impl Application for TransitionTabApp {
        type State = TransitionTabState;

        fn init(&mut self, ctx: &mut AppContext) -> Self::State {
            ctx.motion_policy = MotionPolicy::normal();
            Self::State {
                active_page: 1,
                preview_a_handle: None,
                preview_b_handle: None,
                show_previews: false,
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

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let desc = ContentTransitionHostDesc::new(
                vec![
                    ContentPageSpec::new(1).with_transition_mode(TransitionMode::SingleEnter),
                    ContentPageSpec::new(2).with_transition_mode(TransitionMode::SingleEnter),
                ],
                state.active_page,
            );
            ui.container(
                0x2354_0200,
                RawNodeDesc::container().size(560.0, 240.0),
                |root| {
                    root.container(
                        0x2354_0201,
                        RawNodeDesc::container()
                            .absolute()
                            .bounds(16.0, 16.0, 280.0, 180.0),
                        |slot| {
                            slot.content_transition_host(0x2354_0202, desc, |host, page_id| {
                                let fill = if page_id == 1 {
                                    u32::from(Token::ACCENT.raw())
                                } else {
                                    u32::from(Token::WARNING.raw())
                                };
                                host.container(
                                    0x2354_0210 + page_id,
                                    RawNodeDesc::container().size(280.0, 180.0).fill(fill),
                                    |_| {},
                                );
                            });
                        },
                    );
                    if state.show_previews {
                        if let Some(h_a) = state.preview_a_handle {
                            root.container(
                                0x2354_0220,
                                RawNodeDesc::container()
                                    .absolute()
                                    .bounds(320.0, 16.0, 180.0, 80.0),
                                |ui| {
                                    let desc = ExternalTextureDesc::sharp(
                                        h_a,
                                        Vec2::new(180.0, 80.0),
                                        ObjectFit::Fill,
                                    )
                                    .with_filter(ExternalTextureFilter::Bilinear);
                                    ui.image_external_with(0x2354_0222, desc);
                                },
                            );
                        }
                        if let Some(h_b) = state.preview_b_handle {
                            root.container(
                                0x2354_0221,
                                RawNodeDesc::container()
                                    .absolute()
                                    .bounds(320.0, 112.0, 180.0, 80.0),
                                |ui| {
                                    let desc = ExternalTextureDesc::sharp(
                                        h_b,
                                        Vec2::new(180.0, 80.0),
                                        ObjectFit::Fill,
                                    )
                                    .with_filter(ExternalTextureFilter::Bilinear);
                                    ui.image_external_with(0x2354_0223, desc);
                                },
                            );
                        }
                    }
                },
            );
        }
    }

    let pool = SnapshotCachePool::with_defaults();
    let key_a = SnapshotCacheKey::new(0x2354_0011);
    let key_b = SnapshotCacheKey::new(0x2354_0012);
    let roi = [16.0, 16.0, 280.0, 180.0];

    let mut harness = match OffscreenTestHarness::try_new(TransitionTabApp, 560, 240) {
        Ok(h) => h.with_on_before_render(move |rt| {
            let active_key = if rt.state().active_page == 1 {
                key_a
            } else {
                key_b
            };
            rt.set_active_preview_capture_targets([ActivePreviewCaptureTarget::new(
                active_key, roi,
            )]);
        }),
        Err(OffscreenInitError::NoVulkanDevice(_)) => {
            eprintln!("[skip] no Vulkan device available");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };
    harness
        .runtime_mut()
        .attach_snapshot_cache_pool(pool.clone());

    let frame_a = harness.render_frame(0.0).expect("render initial page 1");
    let color_a = frame_a.pixel(140, 100);
    assert!(pool.peek(key_a).is_some(), "page 1 snapshot must be cached");

    harness.runtime_mut().state_mut().active_page = 2;
    harness.runtime_mut().invalidate();
    let _ = harness
        .render_frame(0.016)
        .expect("render transition start frame");
    assert!(
        pool.peek(key_b).is_none(),
        "mid-transition SingleEnter frame (opacity ~ 0) must NOT be captured into snapshot pool"
    );

    let mut settled_color_b = [0u8; 4];
    for _ in 0..30 {
        let f = harness.render_frame(0.016).expect("advance transition");
        settled_color_b = f.pixel(140, 100);
        if pool.peek(key_b).is_some() {
            break;
        }
    }
    assert!(
        pool.peek(key_b).is_some(),
        "page 2 must be captured automatically once ContentTransitionHost settles"
    );

    let h_a = match harness.runtime_mut().resolve_preview_source(key_a, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for page 1, got {other:?}"),
    };
    let h_b = match harness.runtime_mut().resolve_preview_source(key_b, None) {
        ResolvedPreviewTexture::L1WarmSnapshot(h) => h.handle,
        other => panic!("expected L1WarmSnapshot for page 2, got {other:?}"),
    };
    harness.runtime_mut().state_mut().preview_a_handle = Some(h_a);
    harness.runtime_mut().state_mut().preview_b_handle = Some(h_b);
    harness.runtime_mut().state_mut().show_previews = true;
    harness.runtime_mut().invalidate();
    let frame_verify = harness
        .render_frame(0.016)
        .expect("render settled previews");
    assert_rgb_within(
        frame_verify.pixel(410, 56),
        [color_a[0], color_a[1], color_a[2]],
        3,
        "page 1 L1 preview must stay crisp and uncorrupted",
    );
    assert_rgb_within(
        frame_verify.pixel(410, 152),
        [settled_color_b[0], settled_color_b[1], settled_color_b[2]],
        3,
        "page 2 L1 preview must capture settled opacity=1.0 frame",
    );
}
