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
use unbound_gpu::Renderer;
use unbound_gpu::vram_inventory::{SwapchainVramMeta, VramResourceKind};
use unbound_math::{Rect, Vec2};
use unbound_theme::{ThemeKind, Token};
use unbound_widgets::devtools::{
    VramChannelFilter, VramExportFormat, VramExportState, VramPreviewBinding,
};
use unbound_widgets::{
    ButtonDesc, ButtonVariant, DevToolsAction, DevToolsPanel, ExternalTextureFilter, ObjectFit,
};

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
        harness.runtime().devtools_state().vram.search_query,
        "Glyph"
    );
    harness.key_tap(AppKey::Backspace, Modifiers::default());
    assert_eq!(harness.runtime().devtools_state().vram.search_query, "Glyp");
    harness.key_tap(AppKey::Escape, Modifiers::default());
    assert!(!harness.runtime().devtools_state().vram.search_focused);

    // 7. 预览画布滚轮缩放、拖拽平移与双击重置 Fit。
    let layout = harness
        .runtime()
        .devtools_state()
        .panel_rect(Vec2::new(1080.0, 700.0));
    let preview_probe = Vec2::new(
        layout.origin.x + layout.size.x * 0.75,
        layout.origin.y + layout.size.y * 0.35,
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

    let _ = std::fs::remove_dir_all(&export_dir);
}
