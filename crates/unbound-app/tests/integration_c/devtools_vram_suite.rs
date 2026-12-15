//! DevTools VRAM 检查器宿主闭环与 Lavapipe 无头集成测试（工单 #978）。
//!
//! 覆盖：
//! 1. 关闭 VRAM 面板零采集（ADR-0071）；
//! 2. 开启 VRAM 面板后 L1/L2 采集、选中 R8 资源自动切至 `Red` 通道、剪贴板摘要导出、搜索框输入与滚轮/拖拽/双击交互；
//! 3. 停靠与独立窗口零拷贝预览槽位绑定、`wait_all_in_flight_and_unbind_preview`、冻结态代次变更诚实降级；
//! 4. 异步离屏 Blit PNG 导出在 Lavapipe 无头环境下生成有效 PNG 文件。

use std::sync::Arc;

use unbound_abi::{Dim, Edges, RawNodeDesc};
use unbound_app::testing::{
    InteractionDriver, OffscreenInitError, OffscreenTestHarness, shared_offscreen_gpu,
};
use unbound_app::{
    AppContext, AppEvent, AppKey, Application, DirtyFlags, EventOutcome, ExternalTextureDesc,
    ExternalTextureHandle, Modifiers, ViewBuilder,
};
use unbound_devtools::{
    DevToolsAction, DevToolsPanel, VramChannelFilter, VramExportFormat, VramExportState,
    VramPreviewBinding, compute_panel_layout, vram_props_area_rect,
};
use unbound_gpu::Renderer;
use unbound_gpu::vram_inventory::{SwapchainVramMeta, VramResourceKind};
use unbound_math::{Rect, Vec2};
use unbound_theme::{ThemeKind, Token};
use unbound_widgets::{ButtonDesc, ButtonVariant, ExternalTextureFilter, ObjectFit};

const ROOT_KEY: u64 = 9100;
const LABEL_BTN_KEY: u64 = 9101;

#[derive(Default)]
struct VramTestState {
    external_handle: Option<ExternalTextureHandle>,
}

#[derive(Default)]
struct VramTestApp;

impl Application for VramTestApp {
    type State = VramTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        VramTestState::default()
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .width(Dim::px(1080.0))
                .height(Dim::px(700.0))
                .padding(Edges::all(24.0))
                .fill_token(u32::from(Token::SURFACE.raw())),
            |root| {
                root.button(
                    LABEL_BTN_KEY,
                    ButtonDesc::label("VRAM Probe Target").variant(ButtonVariant::Primary),
                );
                if let Some(handle) = state.external_handle {
                    root.image_external_with(
                        9102,
                        ExternalTextureDesc::sharp(
                            handle,
                            Vec2::new(64.0, 64.0),
                            ObjectFit::Contain,
                        ),
                    );
                }
            },
        );
    }
}

fn init_harness() -> Option<OffscreenTestHarness<VramTestApp>> {
    match OffscreenTestHarness::try_new(VramTestApp, 1080, 700) {
        Ok(mut h) => {
            h = h.with_on_before_render(|rt| {
                rt.set_theme(ThemeKind::Dark);
            });
            let pixels = vec![255u8; 32 * 32 * 4];
            let handle = h
                .runtime_mut()
                .asset_hub_mut()
                .upload_external_rgba8(32, 32, true, pixels);
            h.runtime_mut().state_mut().external_handle = Some(handle);
            h.runtime_mut().request_full_rebuild();
            Some(h)
        }
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping VRAM inspector L3 test: {reason}");
            None
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    }
}

#[test]
fn l3_vram_zero_overhead_when_closed_and_full_lifecycle() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    // 1. 关闭 DevTools 时零采集（ADR-0071）。
    for _ in 0..3 {
        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render baseline frame");
    }
    assert!(!harness.runtime().inspector().enabled());
    assert!(
        harness.runtime().inspector().vram_inventory().is_none(),
        "VRAM inventory must stay None while DevTools is closed"
    );

    // 2. 打开 DevTools 但停留在 Elements 面板时同样零采集。
    harness.key_tap(AppKey::F(12), Modifiers::default());
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render Elements panel frame");
    assert_eq!(
        harness.runtime().devtools_state().active_panel,
        DevToolsPanel::Elements
    );
    assert!(
        harness.runtime().inspector().vram_inventory().is_none(),
        "VRAM inventory must stay None while active_panel != Vram"
    );

    // 3. 切换至 VRAM 面板并渲染，触发 L1 采集。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::OpenVramInspector {
            focus_resource_id: None,
            focus_category: None,
        },
        Vec2::new(1080.0, 700.0),
    );
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render VRAM panel frame");
    let inv = harness
        .runtime()
        .inspector()
        .vram_inventory()
        .expect("VRAM inventory must be populated when Vram panel is open")
        .clone();
    assert!(
        !inv.resources.is_empty(),
        "VRAM resources must not be empty"
    );

    // 4. 选中 R8 图集页时自动切至 Red 通道，并触发 L2 子项采集。
    let r8_id = inv
        .resources
        .iter()
        .find(|r| r.kind == VramResourceKind::GlyphAtlasPage && r.previewable)
        .map(|r| r.id)
        .expect("expected previewable GlyphAtlasPage resource");
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::VramSelectResource(r8_id),
        Vec2::new(1080.0, 700.0),
    );
    assert_eq!(
        harness.runtime().devtools_state().vram.channel,
        VramChannelFilter::Red,
        "selecting R8 resource must auto-switch preview channel to Red"
    );
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render docked VRAM R8 preview frame");
    assert!(
        harness
            .runtime()
            .inspector()
            .vram_sub_items_for(r8_id)
            .is_some(),
        "selecting atlas page must populate L2 sub-items"
    );

    // 5. 剪贴板摘要复制（Markdown & JSON）。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::VramCopySummary(VramExportFormat::Markdown),
        Vec2::new(1080.0, 700.0),
    );
    let md_clip = harness
        .runtime()
        .context()
        .clipboard_get()
        .expect("markdown clipboard must be populated");
    assert!(md_clip.contains("VRAM Inventory Summary"));

    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::VramCopySummary(VramExportFormat::Json),
        Vec2::new(1080.0, 700.0),
    );
    let json_clip = harness
        .runtime()
        .context()
        .clipboard_get()
        .expect("json clipboard must be populated");
    assert!(json_clip.contains("\"tracked_total_bytes\""));

    // 6. VRAM 搜索框聚焦与键盘/文本隔离。
    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::VramFocusSearch(true),
        Vec2::new(1080.0, 700.0),
    );
    assert!(harness.runtime().devtools_state().vram.search_focused);
    harness.text_input("Glyph");
    assert_eq!(
        harness.runtime().devtools_state().vram.search_query(),
        "Glyph"
    );
    harness.key_tap(AppKey::Backspace, Modifiers::default());
    assert_eq!(
        harness.runtime().devtools_state().vram.search_query(),
        "Glyp"
    );
    // #1603 六级 Esc 阶梯第 4 级：有文本先清空且保持焦点，空文本再次按 Esc 失焦。
    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert!(
        harness
            .runtime()
            .devtools_state()
            .vram
            .search_query()
            .is_empty()
    );
    assert!(harness.runtime().devtools_state().vram.search_focused);
    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert!(!harness.runtime().devtools_state().vram.search_focused);

    // 7. 预览画布滚轮缩放、拖拽平移与双击重置 Fit。
    let panel_layout =
        compute_panel_layout(harness.runtime().devtools_state(), Vec2::new(1080.0, 700.0));
    let props_rect = vram_props_area_rect(&panel_layout);
    let preview_h = (panel_layout.detail_rect.size.y - props_rect.size.y).max(1.0);
    let preview_probe = Vec2::new(
        panel_layout.detail_rect.origin.x + panel_layout.detail_rect.size.x * 0.5,
        panel_layout.detail_rect.origin.y + preview_h * 0.5,
    );
    harness.wheel(preview_probe, Vec2::new(0.0, 2.0));
    assert!(!harness.runtime().devtools_state().vram.fit_mode);
    assert!(harness.runtime().devtools_state().vram.zoom > 1.0);

    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::VramPreviewPanDelta(Vec2::new(24.0, -12.0)),
        Vec2::new(1080.0, 700.0),
    );
    assert_ne!(harness.runtime().devtools_state().vram.pan, Vec2::ZERO);

    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::VramPreviewResetFit,
        Vec2::new(1080.0, 700.0),
    );
    assert!(harness.runtime().devtools_state().vram.fit_mode);
    assert_eq!(harness.runtime().devtools_state().vram.pan, Vec2::ZERO);
}

#[test]
fn l3_vram_undocked_slot_binding_wait_unbind_and_frozen_stale_degradation() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::OpenVramInspector {
            focus_resource_id: None,
            focus_category: None,
        },
        Vec2::new(1080.0, 700.0),
    );
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render initial VRAM frame");

    let ext_res = harness
        .runtime()
        .inspector()
        .vram_inventory()
        .expect("VRAM inventory present")
        .resources
        .iter()
        .find(|r| r.kind == VramResourceKind::ExternalTexture && r.previewable)
        .cloned()
        .expect("expected external texture resource");

    // 1. 独立窗口共享同一 Arc<Gpu> 绑定与 wait_all_in_flight_and_unbind_preview 验证。
    let binding = VramPreviewBinding {
        resource_id: ext_res.id,
        kind: ext_res.kind,
        bindless_slot: ext_res.bindless_slot,
        layer_index: ext_res.layer_index,
        dest_rect: Rect::new(0.0, 0.0, 64.0, 64.0),
        uv_min: [0.0, 0.0],
        uv_max: [1.0, 1.0],
        channel: VramChannelFilter::Rgba,
        filter: ExternalTextureFilter::Linear,
        linear_source: false,
    };

    let gpu = shared_offscreen_gpu().expect("shared gpu");
    let mut undocked_renderer =
        Renderer::new_shared(Arc::clone(&gpu), 320, 240).expect("undocked shared renderer");
    {
        let (rt, host_renderer) = harness.runtime_and_renderer_mut();
        let host_renderer = host_renderer.expect("host renderer");
        let (target_key, view) = rt
            .resolve_undocked_vram_preview(host_renderer, Some(binding))
            .expect("undocked preview target must resolve while live");
        assert_eq!(target_key.resource_id, ext_res.id);
        let slot = undocked_renderer
            .bind_vram_preview_view(view)
            .expect("bind undocked preview view");
        assert_eq!(undocked_renderer.vram_preview_slot(), Some(slot));
    }
    undocked_renderer
        .wait_all_in_flight_and_unbind_preview()
        .expect("wait_all_in_flight_and_unbind_preview must succeed");
    undocked_renderer.destroy();

    // 2. 冻结态下销毁宿主外部纹理 -> 代次/存活校验失败，诚实降级为不可预览。
    harness
        .runtime_mut()
        .dispatch_devtools_action(DevToolsAction::VramToggleFreeze, Vec2::new(1080.0, 700.0));
    assert!(harness.runtime().devtools_state().vram.frozen);

    let handle = harness
        .runtime_mut()
        .state_mut()
        .external_handle
        .take()
        .expect("external handle");
    harness
        .runtime_mut()
        .asset_hub_mut()
        .release_external_texture(handle);
    harness.runtime_mut().request_full_rebuild();
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render after releasing external texture");

    {
        let (rt, host_renderer) = harness.runtime_and_renderer_mut();
        let host_renderer = host_renderer.expect("host renderer");
        let resolved = rt.resolve_undocked_vram_preview(host_renderer, Some(binding));
        assert!(
            resolved.is_none(),
            "frozen preview of destroyed texture must resolve to None"
        );
    }
    let degraded = harness
        .runtime()
        .inspector()
        .vram_inventory()
        .and_then(|inv| inv.resources.iter().find(|r| r.id == ext_res.id))
        .expect("frozen snapshot still keeps entry");
    assert!(
        !degraded.previewable,
        "frozen resource whose underlying texture was destroyed must be marked non-previewable"
    );
}

#[test]
fn l3_vram_async_offscreen_blit_png_export_writes_valid_png() {
    let Some(mut harness) = init_harness() else {
        return;
    };

    let export_dir =
        std::env::temp_dir().join(format!("unbound-ui-vram-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&export_dir);
    std::fs::create_dir_all(&export_dir).expect("create temp export dir");
    harness
        .runtime_mut()
        .set_vram_export_dir(Some(export_dir.clone()));

    harness.runtime_mut().dispatch_devtools_action(
        DevToolsAction::OpenVramInspector {
            focus_resource_id: None,
            focus_category: None,
        },
        Vec2::new(1080.0, 700.0),
    );
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render VRAM panel frame");

    let target_id = harness
        .runtime()
        .inspector()
        .vram_inventory()
        .expect("VRAM inventory present")
        .resources
        .iter()
        .find(|r| r.kind == VramResourceKind::ExternalTexture && r.previewable)
        .map(|r| r.id)
        .expect("expected previewable ExternalTexture");

    harness.runtime_mut().queue_vram_png_export(target_id);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut completed_msg = None;
    while std::time::Instant::now() < deadline {
        {
            let (rt, renderer) = harness.runtime_and_renderer_mut();
            if let Some(renderer) = renderer {
                let meta = SwapchainVramMeta {
                    width: 1080,
                    height: 700,
                    image_count: 1,
                    format: unbound_gpu::vk::Format::B8G8R8A8_SRGB,
                    estimated_bytes: 1080 * 700 * 4,
                };
                let _ = rt.sync_vram_inspector(renderer, meta);
            }
        }
        match &harness.runtime().devtools_state().vram.export_state {
            VramExportState::Completed { message, .. } => {
                completed_msg = Some(message.clone());
                break;
            }
            VramExportState::Failed { message, .. } => {
                panic!("VRAM PNG export failed unexpectedly: {message}");
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }

    assert!(
        completed_msg.is_some(),
        "VRAM PNG export did not complete within timeout"
    );
    let expected_png = export_dir.join(format!("vram_{target_id:016x}_full.png"));
    let png_bytes = std::fs::read(&expected_png).expect("exported PNG file must exist");
    assert!(
        png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "exported file must have valid PNG magic header"
    );
    assert!(png_bytes.len() > 64, "exported PNG must be non-trivial");

    let decoder = png::Decoder::new(std::io::Cursor::new(&png_bytes));
    let mut reader = decoder.read_info().expect("decode exported PNG header");
    let mut decoded = vec![0u8; reader.output_buffer_size().expect("png buffer size")];
    let info = reader
        .next_frame(&mut decoded)
        .expect("decode exported PNG frame");
    assert_eq!(info.width, 32);
    assert_eq!(info.height, 32);
    assert!(
        decoded[..info.buffer_size()].iter().any(|&b| b != 0),
        "exported PNG pixels must not be all-zero"
    );

    let _ = std::fs::remove_dir_all(&export_dir);
}

#[cfg(feature = "control-plane")]
mod control_plane_vram_tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use unbound_abi::{Dim, Edges, RawNodeDesc};
    use unbound_app::control_plane::{
        ControlPlaneConfig, ControlPlaneGateway, ControlPlanePolicy, DevToolsNavigateRequest,
        DevToolsNavigateResponse, DevToolsPanelTarget, PerfMemoryResponse,
        PerfVramResourcesResponse, ScopedHostHooks, WindowSummary,
    };
    use unbound_app::ctl::run_ctl_args;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_app::{
        AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome,
        ExternalTextureDesc, ExternalTextureHandle, ViewBuilder,
    };
    use unbound_devtools::DevToolsPanel;
    use unbound_gpu::vram_inventory::SwapchainVramMeta;
    use unbound_gpu::{
        CustomViewportPass, GpuVramInventorySnapshot, Renderer, ViewportId, ViewportPassContext,
        ViewportRenderPassDesc,
    };
    use unbound_math::Vec2;
    use unbound_theme::{ThemeKind, Token};
    use unbound_widgets::{
        ButtonDesc, ButtonVariant, CustomViewportDesc, MetricAvailability, ObjectFit,
    };

    #[derive(Default)]
    struct VramCpState {
        labeled_ext: Option<ExternalTextureHandle>,
        unnamed_ext: Option<ExternalTextureHandle>,
    }

    #[derive(Default)]
    struct VramCpApp;

    impl Application for VramCpApp {
        type State = VramCpState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            VramCpState::default()
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            view.container(
                9200,
                RawNodeDesc::container()
                    .column()
                    .width(Dim::px(1080.0))
                    .height(Dim::px(700.0))
                    .padding(Edges::all(24.0))
                    .gap(12.0)
                    .fill_token(u32::from(Token::SURFACE.raw())),
                |root| {
                    root.button(
                        9201,
                        ButtonDesc::label("VRAM ControlPlane Target")
                            .variant(ButtonVariant::Primary),
                    );
                    if let Some(handle) = state.labeled_ext {
                        root.image_external_with(
                            9202,
                            ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(48.0, 48.0),
                                ObjectFit::Contain,
                            ),
                        );
                    }
                    if let Some(handle) = state.unnamed_ext {
                        root.image_external_with(
                            9203,
                            ExternalTextureDesc::sharp(
                                handle,
                                Vec2::new(48.0, 48.0),
                                ObjectFit::Contain,
                            ),
                        );
                    }
                    root.custom_viewport(
                        9204,
                        CustomViewportDesc::new(ViewportId::new(77))
                            .with_size(Vec2::new(160.0, 120.0))
                            .with_alt("Labeled Custom Viewport"),
                    );
                },
            );
        }
    }

    #[derive(Debug)]
    struct LabeledViewportPass {
        id: ViewportId,
    }

    impl CustomViewportPass for LabeledViewportPass {
        fn viewport_id(&self) -> ViewportId {
            self.id
        }

        fn debug_label(&self) -> Option<&str> {
            Some("scene_viewport_main")
        }

        fn render_pass_desc(&self) -> ViewportRenderPassDesc {
            let mut desc = ViewportRenderPassDesc::new(self.id);
            desc.clear_color = [0.15, 0.45, 0.85, 1.0];
            desc
        }

        fn record_pass(&mut self, _ctx: &ViewportPassContext<'_>) {}
    }

    struct OffscreenVramHooks<'a> {
        renderer: Option<&'a mut Renderer>,
        swapchain_meta: SwapchainVramMeta,
    }

    impl<A: Application> ScopedHostHooks<A> for OffscreenVramHooks<'_> {
        fn collect_vram_inventory(
            &mut self,
            runtime: &mut AppRuntime<A>,
        ) -> Option<GpuVramInventorySnapshot> {
            self.renderer
                .as_deref()
                .map(|renderer| runtime.collect_vram_inventory_l1(renderer, self.swapchain_meta))
        }
    }

    fn raw_http_request(
        addr: &str,
        method: &str,
        path: &str,
        host: &str,
        auth_header: &str,
        body: Option<&str>,
    ) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).expect("connect loopback gateway");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("set read timeout");
        let body_bytes = body.unwrap_or("").as_bytes();
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: {auth_header}\r\nConnection: close\r\n"
        );
        if !body_bytes.is_empty() || method == "POST" {
            req.push_str("Content-Type: application/json\r\n");
            req.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).expect("write header");
        if !body_bytes.is_empty() {
            stream.write_all(body_bytes).expect("write body");
        }
        stream.flush().expect("flush");

        let mut raw = String::new();
        stream.read_to_string(&mut raw).expect("read response");
        let (head, resp_body) = raw.split_once("\r\n\r\n").expect("http separator");
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .expect("http status code");
        (status, resp_body.to_owned())
    }

    #[test]
    fn l3_control_plane_vram_resources_labels_pagination_and_navigate_roundtrip() {
        let mut harness = match OffscreenTestHarness::try_new(VramCpApp, 1080, 700) {
            Ok(h) => h
                .with_on_before_render(|rt| {
                    rt.set_theme(ThemeKind::Dark);
                })
                .with_viewport_pass(Box::new(LabeledViewportPass {
                    id: ViewportId::new(77),
                }))
                .expect("register labeled 3D viewport pass"),
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping ControlPlane VRAM L3 test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        // 1. 注入带标签与无标签外部纹理、TileAtlas 瓦片标签，并保持 DevTools 处于关闭态。
        let ext_pixels_a = vec![0x88u8; 32 * 32 * 4];
        let ext_pixels_b = vec![0x44u8; 24 * 24 * 4];
        let tile_cell_len = harness
            .runtime()
            .asset_hub()
            .tile_atlas()
            .layout()
            .cell_byte_len();
        {
            let rt = harness.runtime_mut();
            let h_labeled = rt
                .asset_hub_mut()
                .upload_external_rgba8(32, 32, true, ext_pixels_a);
            rt.asset_hub_mut()
                .set_external_texture_label(h_labeled, "hero_albedo_tex");
            let h_unnamed = rt
                .asset_hub_mut()
                .upload_external_rgba8(24, 24, true, ext_pixels_b);
            let tile_handle = rt
                .asset_hub_mut()
                .tile_atlas_mut()
                .upload_tile(vec![0x77u8; tile_cell_len])
                .expect("upload tile for VRAM suite");
            rt.asset_hub_mut()
                .tile_atlas_mut()
                .set_tile_label(tile_handle, "tile://map/0_0");
            rt.state_mut().labeled_ext = Some(h_labeled);
            rt.state_mut().unnamed_ext = Some(h_unnamed);
            rt.request_full_rebuild();
        }

        let _ = harness
            .render_frame(1.0 / 60.0)
            .expect("render initial ControlPlane VRAM frame");
        let swapchain_meta = SwapchainVramMeta {
            width: 1080,
            height: 700,
            image_count: 1,
            format: unbound_gpu::vk::Format::B8G8R8A8_SRGB,
            estimated_bytes: 1080 * 700 * 4,
        };
        {
            let (rt, renderer_opt) = harness.runtime_and_renderer_mut();
            let renderer = renderer_opt.expect("offscreen renderer");
            rt.finish_gpu_frame_telemetry(renderer, swapchain_meta.estimated_bytes, 1.0, false);
        }
        assert!(
            !harness.runtime().inspector().is_open(),
            "DevTools must stay closed before ControlPlane queries"
        );

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("unbound-vram-cp-{}-{nanos}", std::process::id()));
        let cfg = ControlPlaneConfig::default()
            .with_app_name("vram-suite-e2e")
            .with_policy(ControlPlanePolicy::Enabled)
            .with_http_loopback(true)
            .with_runtime_dir(dir.clone());
        let gw = ControlPlaneGateway::start(cfg).expect("start gateway");
        let addr = gw.tcp_addr().expect("tcp addr").to_string();
        let token = gw.token().expect("gateway token").to_owned();
        let auth = format!("Bearer {token}");
        let handle = gw.register_window(WindowSummary {
            id: 1,
            title: "VRAM Suite Main".to_owned(),
            is_main: true,
            is_focused: true,
            width: 1080,
            height: 700,
        });

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let addr_bg = addr.clone();
        let auth_bg = auth.clone();
        let token_bg = token.clone();

        let client = std::thread::spawn(move || {
            // A. 验证分页查询与 12 类字节合计一致性（DevTools 仍关闭）。
            let (st, mem_body) =
                raw_http_request(&addr_bg, "GET", "/perf/memory", &addr_bg, &auth_bg, None);
            assert_eq!(st, 200, "GET /perf/memory failed: {mem_body}");
            let mem_resp: PerfMemoryResponse =
                serde_json::from_str(&mem_body).expect("deserialize PerfMemoryResponse");

            let (st, page_body) = raw_http_request(
                &addr_bg,
                "GET",
                "/perf/vram/resources?offset=0&limit=2",
                &addr_bg,
                &auth_bg,
                None,
            );
            assert_eq!(st, 200, "GET /perf/vram/resources page failed: {page_body}");
            let page_resp: PerfVramResourcesResponse =
                serde_json::from_str(&page_body).expect("deserialize PerfVramResourcesResponse");
            assert_eq!(page_resp.offset, 0);
            assert_eq!(page_resp.limit, 2);
            assert!(page_resp.resources.len() <= 2);
            assert!(page_resp.total_resources >= 4);
            assert_eq!(page_resp.categories.len(), 12);
            let cat_sum: u64 = page_resp.categories.iter().map(|c| c.bytes).sum();
            assert_eq!(
                cat_sum, page_resp.tracked_total_bytes,
                "12-category sum must equal tracked_total_bytes"
            );
            assert_eq!(
                page_resp.tracked_total_bytes,
                mem_resp.vram.ledger.total_tracked_bytes(),
                "GET /perf/vram/resources tracked_total_bytes must match GET /perf/memory"
            );

            // B. 验证 Lavapipe 软光栅下 VK_EXT_memory_budget 诚实降级或硬件 Available 结构。
            match &page_resp.budget.availability {
                MetricAvailability::Unavailable { reason } => {
                    assert!(!reason.is_empty());
                }
                MetricAvailability::Available => {
                    assert!(page_resp.budget.driver_usage_bytes.is_some());
                    assert!(page_resp.budget.driver_budget_bytes.is_some());
                }
            }

            // C. 验证 ExternalTexture 标签透传与未命名本地化回退。
            let (st, ext_body) = raw_http_request(
                &addr_bg,
                "GET",
                "/perf/vram/resources?category=ExternalTexture",
                &addr_bg,
                &auth_bg,
                None,
            );
            assert_eq!(st, 200, "ExternalTexture query failed: {ext_body}");
            let ext_resp: PerfVramResourcesResponse =
                serde_json::from_str(&ext_body).expect("deserialize ExternalTexture response");
            assert!(
                ext_resp
                    .resources
                    .iter()
                    .any(|r| r.debug_label.as_deref() == Some("hero_albedo_tex")
                        && r.display_name == "hero_albedo_tex"),
                "expected labeled external texture `hero_albedo_tex`"
            );
            assert!(
                ext_resp
                    .resources
                    .iter()
                    .any(|r| r.debug_label.is_none() && !r.display_name.is_empty()),
                "expected unnamed external texture with localized fallback display_name"
            );

            // D. 验证 CustomViewportPass::debug_label 透传。
            let (st, vp_body) = raw_http_request(
                &addr_bg,
                "GET",
                "/perf/vram/resources?category=CustomViewport",
                &addr_bg,
                &auth_bg,
                None,
            );
            assert_eq!(st, 200, "CustomViewport query failed: {vp_body}");
            let vp_resp: PerfVramResourcesResponse =
                serde_json::from_str(&vp_body).expect("deserialize CustomViewport response");
            assert!(
                vp_resp
                    .resources
                    .iter()
                    .any(|r| r.debug_label.as_deref() == Some("scene_viewport_main")),
                "expected CustomViewport debug_label `scene_viewport_main`"
            );

            // E. 验证 TileAtlasPool::set_tile_label 与 includeSubItems=true L2 子项采集。
            let (st, tile_body) = raw_http_request(
                &addr_bg,
                "GET",
                "/perf/vram/resources?category=TileAtlas&includeSubItems=true",
                &addr_bg,
                &auth_bg,
                None,
            );
            assert_eq!(st, 200, "TileAtlas query failed: {tile_body}");
            let tile_resp: PerfVramResourcesResponse =
                serde_json::from_str(&tile_body).expect("deserialize TileAtlas response");
            assert!(
                tile_resp.resources.iter().any(|r| {
                    r.sub_items.as_ref().is_some_and(|items| {
                        items.iter().any(|item| item.label == "tile://map/0_0")
                    })
                }),
                "expected TileAtlas L2 sub-item with label `tile://map/0_0`"
            );

            // F. 验证按 resourceId 单独查询自动返回 L2 sub_items。
            let glyph_id = page_resp
                .resources
                .first()
                .map(|r| r.id)
                .expect("at least one resource");
            let (st, single_body) = raw_http_request(
                &addr_bg,
                "GET",
                &format!("/perf/vram/resources?resourceId={glyph_id}"),
                &addr_bg,
                &auth_bg,
                None,
            );
            assert_eq!(st, 200, "resourceId query failed: {single_body}");
            let single_resp: PerfVramResourcesResponse =
                serde_json::from_str(&single_body).expect("deserialize resourceId response");
            assert_eq!(single_resp.resources.len(), 1);
            assert!(single_resp.resources[0].sub_items.is_some());

            // G. 验证 POST /devtools/navigate panel: "vram" 与 ctl 子命令联动。
            let nav_req = serde_json::to_string(&DevToolsNavigateRequest {
                open: Some(true),
                panel: Some(DevToolsPanelTarget::Vram),
                perf_view: None,
                highlight_node_key: None,
                highlight_primitive: None,
                ..DevToolsNavigateRequest::default()
            })
            .expect("serialize DevToolsNavigateRequest");
            let (st, nav_body) = raw_http_request(
                &addr_bg,
                "POST",
                "/devtools/navigate",
                &addr_bg,
                &auth_bg,
                Some(&nav_req),
            );
            assert_eq!(st, 200, "POST /devtools/navigate vram failed: {nav_body}");
            let nav_resp: DevToolsNavigateResponse =
                serde_json::from_str(&nav_body).expect("deserialize DevToolsNavigateResponse");
            assert!(nav_resp.open);
            assert_eq!(nav_resp.panel, DevToolsPanelTarget::Vram);

            let ctl_base = vec![
                "--addr".to_owned(),
                addr_bg.clone(),
                "--token".to_owned(),
                token_bg.clone(),
            ];
            let mut ctl_vram_args = ctl_base.clone();
            ctl_vram_args.extend([
                "perf".to_owned(),
                "vram".to_owned(),
                "--limit".to_owned(),
                "3".to_owned(),
            ]);
            run_ctl_args(&ctl_vram_args, None).expect("ctl perf vram");

            let mut ctl_nav_args = ctl_base;
            ctl_nav_args.extend([
                "devtools".to_owned(),
                "navigate".to_owned(),
                "--open".to_owned(),
                "--panel".to_owned(),
                "vram".to_owned(),
            ]);
            run_ctl_args(&ctl_nav_args, None).expect("ctl devtools navigate --panel vram");

            stop_bg.store(true, Ordering::Relaxed);
        });

        let cp_deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !stop.load(Ordering::Relaxed) && std::time::Instant::now() < cp_deadline {
            let (rt, renderer_opt) = harness.runtime_and_renderer_mut();
            let mut hooks = OffscreenVramHooks {
                renderer: renderer_opt,
                swapchain_meta,
            };
            handle.drain_with_hooks(rt, 1, None, Some(&mut hooks), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            stop.load(Ordering::Relaxed),
            "ControlPlane VRAM client timed out before signalling stop"
        );

        client.join().expect("join ControlPlane VRAM test client");
        assert!(harness.runtime().inspector().is_open());
        assert_eq!(
            harness.runtime().devtools_state().active_panel,
            DevToolsPanel::Vram
        );

        drop(gw);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
