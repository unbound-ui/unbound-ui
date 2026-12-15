//! 托管 `ExternalTextureHandle` 原位覆写、纯 `PAINT` 局部脏区与只读隔离离屏沙盒集成测试（ADR-0117）。
//!
//! 验证内容：
//! 1. `AssetHub::bind_shared_snapshot_texture` 与 `overwrite_shared_snapshot_texture`
//!    保持同一 Bindless 槽位号不变，旧快照经 `DeferredDestroyQueue` 安全退役；
//! 2. 固定尺寸预览容器仅纹理内容原位覆写时，CPU 命中 `Tier1ZeroLayout`（零布局重排）
//!    且 GPU 命中局部 `PartialRedraw`；
//! 3. `capture_subtree_snapshot_offscreen` 不二次触发 `app.view()`；
//! 4. `capture_offscreen_sandbox_snapshot` 严格隔离，不修改主 `WidgetStateStore`、焦点或命中树。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use unbound_app::CpuRedrawTier;
use unbound_app::prelude::*;
use unbound_widgets::{ButtonDesc, ObjectFit};

const BTN_KEY: u64 = 8101;
const SUBTREE_KEY: u64 = 8102;
const PREVIEW_WRAPPER_KEY: u64 = 8103;
const PREVIEW_KEY: u64 = 8104;
const SANDBOX_ONLY_KEY: u64 = 8199;

struct SnapshotSandboxState {
    preview_handle: Option<ExternalTextureHandle>,
    view_calls: Arc<AtomicUsize>,
    clicks: u32,
}

#[derive(Default)]
struct SnapshotSandboxApp {
    view_calls: Arc<AtomicUsize>,
}

impl Application for SnapshotSandboxApp {
    type State = SnapshotSandboxState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SnapshotSandboxState {
            preview_handle: None,
            view_calls: Arc::clone(&self.view_calls),
            clicks: 0,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event
            && node == BTN_KEY
        {
            state.clicks += 1;
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        state.view_calls.fetch_add(1, Ordering::Relaxed);
        {
            let mut slot = view.use_state::<u32>(BTN_KEY);
            if *slot == 0 {
                *slot = 42;
            }
        }
        view.button(
            BTN_KEY,
            ButtonDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), "Primary"),
        );
        view.container(
            SUBTREE_KEY,
            RawNodeDesc::container()
                .size(120.0, 80.0)
                .fill(0xFF33_6699u32),
            |_view| {},
        );
        if let Some(handle) = state.preview_handle {
            view.container(
                PREVIEW_WRAPPER_KEY,
                RawNodeDesc::container().size(96.0, 64.0),
                |view| {
                    view.image_external_with(
                        PREVIEW_KEY,
                        ExternalTextureDesc::sharp(handle, Vec2::new(96.0, 64.0), ObjectFit::Fill),
                    );
                },
            );
        }
    }
}

#[test]
fn managed_snapshot_in_place_overwrite_preserves_slot_hits_paint_damage_and_isolates_sandbox() {
    let view_calls = Arc::new(AtomicUsize::new(0));
    let app = SnapshotSandboxApp {
        view_calls: Arc::clone(&view_calls),
    };
    let Ok(mut harness) = OffscreenTestHarness::try_new(app, 320, 240) else {
        return;
    };
    harness.set_partial_redraw_enabled(true);

    // 1. 首帧建立主窗口场景基线，并验证沙盒零状态污染。
    let _ = harness.render_frame(0.016).expect("initial frame");
    let rt = harness.runtime_mut();
    rt.focus_node(Some(BTN_KEY));
    let _ = harness.render_frame(0.016).expect("focused baseline frame");

    let calls_before_capture = view_calls.load(Ordering::Relaxed);
    let state_before = harness.runtime().state_store().get::<u32>(BTN_KEY).copied();
    let focus_before = harness.runtime().context().focused_raw();
    assert_eq!(state_before, Some(42));
    assert_eq!(focus_before, Some(BTN_KEY));

    // 2. 从最近帧 Scene 截取子树并执行 2x 超采线性降采样（不得二次触发 app.view()）。
    let subtree_tex = harness
        .capture_subtree_snapshot_offscreen(SUBTREE_KEY, 2.0, unbound_gpu::SnapshotFeather::NONE)
        .expect("capture subtree")
        .expect("subtree exists");
    assert_eq!(subtree_tex.physical_size(), (120, 80));
    assert_eq!(
        view_calls.load(Ordering::Relaxed),
        calls_before_capture,
        "subtree capture must not re-invoke app.view()"
    );

    // 3. 在只读隔离沙盒中声明冲突键与新状态键，硬断言主状态树、焦点与命中树零污染。
    let sandbox_tex = harness
        .capture_offscreen_sandbox_snapshot(
            Vec2::new(96.0, 64.0),
            2.0,
            unbound_gpu::SnapshotFeather {
                right_dp: 8.0,
                bottom_dp: 8.0,
            },
            |_state, sb_view| {
                {
                    let mut s = sb_view.use_state::<u32>(SANDBOX_ONLY_KEY);
                    *s = 999;
                }
                sb_view.button(
                    SANDBOX_ONLY_KEY,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 100.0, 32.0), "Sandbox"),
                );
                sb_view.container(
                    SANDBOX_ONLY_KEY + 1,
                    RawNodeDesc::container()
                        .size(96.0, 64.0)
                        .fill(0xFF22_3344u32),
                    |_sb| {},
                );
            },
        )
        .expect("sandbox snapshot");
    assert_eq!(sandbox_tex.physical_size(), (96, 64));
    assert_eq!(
        harness.runtime().state_store().get::<u32>(SANDBOX_ONLY_KEY),
        None
    );
    assert_eq!(
        harness.runtime().state_store().get::<u32>(BTN_KEY).copied(),
        state_before
    );
    assert_eq!(harness.runtime().context().focused_raw(), focus_before);
    assert_eq!(harness.runtime().widget_rect(SANDBOX_ONLY_KEY), None);
    assert!(harness.runtime().widget_rect(BTN_KEY).is_some());

    // 4. 绑定首个快照纹理至托管 ExternalTextureHandle。
    let handle = harness
        .runtime_mut()
        .asset_hub_mut()
        .bind_shared_snapshot_texture_labeled("tab-preview", subtree_tex);
    harness.runtime_mut().state_mut().preview_handle = Some(handle);
    harness.runtime_mut().invalidate();
    let _ = harness.render_frame(0.016).expect("bind snapshot frame");

    let initial_slot = harness
        .runtime()
        .asset_hub()
        .external_texture_slot(handle)
        .expect("ready external snapshot slot")
        .0;

    // 稳定一帧以确保局部重绘进入稳态基线。
    let _ = harness.render_frame(0.016).expect("steady frame");

    // 5. 使用新快照原位覆写同一 ExternalTextureHandle：
    //    - Bindless 槽位号必须保持不变；
    //    - CPU 必须命中 Tier1ZeroLayout（纯 PAINT，不触发布局重排）；
    //    - GPU 必须命中局部 PartialRedraw 且仅覆盖预览容器脏区。
    let prev_tier1_count = harness.runtime().tier1_zero_layout_frames();
    assert!(
        harness
            .runtime_mut()
            .asset_hub_mut()
            .overwrite_shared_snapshot_texture(handle, sandbox_tex)
    );
    let _ = harness
        .render_frame(0.016)
        .expect("in-place overwrite frame");

    let after_slot = harness
        .runtime()
        .asset_hub()
        .external_texture_slot(handle)
        .expect("slot after overwrite")
        .0;
    assert_eq!(after_slot, initial_slot);
    assert_eq!(
        harness.runtime().last_cpu_redraw_tier(),
        CpuRedrawTier::Tier1ZeroLayout
    );
    assert!(harness.runtime().tier1_zero_layout_frames() > prev_tier1_count);
    let gpu_damage = harness
        .last_gpu_render_damage()
        .expect("in-place overwrite must trigger partial GPU damage");
    assert!(!gpu_damage.is_empty());
    assert!(
        gpu_damage.width() <= 104 && gpu_damage.height() <= 72,
        "damage must stay bounded to preview container: {gpu_damage:?}"
    );

    // 6. 连续多次原位覆写并释放，验证 DeferredDestroyQueue 延迟销毁无异常。
    for _ in 0..3 {
        let next_tex = harness
            .capture_subtree_snapshot_offscreen(
                SUBTREE_KEY,
                2.0,
                unbound_gpu::SnapshotFeather::NONE,
            )
            .expect("repeat subtree capture")
            .expect("subtree");
        assert!(
            harness
                .runtime_mut()
                .asset_hub_mut()
                .overwrite_shared_snapshot_texture(handle, next_tex)
        );
        let _ = harness.render_frame(0.016).expect("repeat overwrite frame");
        assert_eq!(
            harness
                .runtime()
                .asset_hub()
                .external_texture_slot(handle)
                .map(|s| s.0),
            Some(initial_slot)
        );
    }

    assert!(
        harness
            .runtime_mut()
            .asset_hub_mut()
            .release_external_texture(handle)
    );
    harness.runtime_mut().state_mut().preview_handle = None;
    let _ = harness.render_frame(0.016).expect("release cleanup frame");
}


// ============================================================================
// #1751 端到端真像素集成测试：
// 1. OffscreenSnapshotHost / BeforeRenderContext 对称受管捕获 + 沙盒只读 AssetHub
//    查询 + 光栅化前强制图集 flush（首次文字/图标非空白真像素）；
// 2. tooltip_with 低 z 自定义子内容不被外壳遮挡 + 折叠垂直标签栏展开浮层锚点不被误拦截
//    + 待绑外部纹理绑定后可靠唤醒重绘。
// ============================================================================

const RICH_SUBTREE_KEY: u64 = 8201;
const RICH_PREVIEW_KEY: u64 = 8202;
const RICH_SANDBOX_TEXT_KEY: u64 = 8203;
const RICH_SANDBOX_BTN_KEY: u64 = 8204;
const RICH_SANDBOX_BG_KEY: u64 = 8205;
const RICH_SANDBOX_EXT_KEY: u64 = 8206;

#[derive(Default)]
struct ManagedHostPixelState {
    existing_ext: Option<ExternalTextureHandle>,
    preview_handle: Option<ExternalTextureHandle>,
    stage: u8,
    sandbox_saw_existing_ready: bool,
    sandbox_polluted_handle: Option<ExternalTextureHandle>,
}

#[derive(Default)]
struct ManagedHostPixelApp;

impl Application for ManagedHostPixelApp {
    type State = ManagedHostPixelState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ManagedHostPixelState::default()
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
        // 主窗鲜明蓝色子树，供首轮受管子树捕获验证真实非空白像素。
        view.container(
            RICH_SUBTREE_KEY,
            RawNodeDesc::container()
                .absolute()
                .bounds(0.0, 0.0, 120.0, 80.0)
                .fill_rgba([0x1E, 0x88, 0xE5, 0xFF]),
            |_v| {},
        );
        if let Some(handle) = state.preview_handle {
            view.container(
                RICH_PREVIEW_KEY,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(140.0, 20.0, 120.0, 80.0),
                |v| {
                    v.image_external_with(
                        RICH_PREVIEW_KEY + 1,
                        ExternalTextureDesc::sharp(handle, Vec2::new(120.0, 80.0), ObjectFit::Fill),
                    );
                },
            );
        }
    }
}

#[test]
fn before_render_context_host_captures_real_pixels_flushes_sandbox_atlases_and_keeps_readonly_assets()
{
    let Ok(mut harness) = OffscreenTestHarness::try_new(ManagedHostPixelApp, 320, 240) else {
        return;
    };
    harness.set_partial_redraw_enabled(true);

    // 预上传一张主 AssetHub 外部纹理，用于验证沙盒期间只读可见就绪态及待绑态唤醒脏标志。
    let mut red_rgba = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        red_rgba.extend_from_slice(&[230, 40, 40, 255]);
    }
    let existing_ext = harness
        .runtime_mut()
        .asset_hub_mut()
        .upload_external_rgba8(16, 16, true, red_rgba);
    harness.runtime_mut().state_mut().existing_ext = Some(existing_ext);
    assert!(
        harness.runtime().has_pending_dirty(),
        "pending external texture must mark runtime dirty for wakeup"
    );
    let _ = harness.render_frame(0.016).expect("baseline frame");
    assert!(
        harness
            .runtime()
            .asset_hub()
            .external_texture_slot(existing_ext)
            .is_some(),
        "existing external texture must be ready in main AssetHub"
    );

    // 通过对称的 on_before_render_context（严禁触碰裸 Renderer）驱动：
    // stage 1: 受管子树捕获 + 首次绑定；
    // stage 2: 受管沙盒捕获（只读查询主 AssetHub + 首次光栅化文字与图标 + 原位覆写）。
    harness.set_on_before_render_context(|ctx| {
        assert!(
            ctx.has_snapshot_host(),
            "OffscreenTestHarness must provide OffscreenSnapshotHost"
        );
        let stage = ctx.runtime().state().stage;
        if stage == 1 {
            let tex = ctx
                .capture_subtree_offscreen(RICH_SUBTREE_KEY, 2.0, unbound_gpu::SnapshotFeather::NONE)
                .expect("managed subtree capture")
                .expect("subtree exists");
            assert_eq!(tex.physical_size(), (120, 80));
            let handle = ctx
                .runtime_mut()
                .asset_hub_mut()
                .bind_shared_snapshot_texture_labeled("managed-host-preview", tex);
            ctx.runtime_mut().state_mut().preview_handle = Some(handle);
            ctx.runtime_mut().state_mut().stage = 0;
            return DirtyFlags::ALL;
        }
        if stage == 2 {
            let existing = ctx.runtime().state().existing_ext.expect("existing ext");
            let mut saw_ready = false;
            let mut polluted = None;
            let tex = ctx
                .capture_sandbox_offscreen(
                    Vec2::new(120.0, 80.0),
                    2.0,
                    unbound_gpu::SnapshotFeather::NONE,
                    |_state, sb_view| {
                        // 验证沙盒内可只读查询主 AssetHub 已有外部纹理就绪态。
                        saw_ready = sb_view.assets().external_texture_slot(existing).is_some();
                        // 故意在沙盒内执行写操作，验证结束后绝不污染主 AssetHub。
                        polluted = Some(sb_view.upload_external_rgba8(
                            2,
                            2,
                            true,
                            vec![255; 2 * 2 * 4],
                        ));
                        sb_view.container(
                            RICH_SANDBOX_BG_KEY,
                            RawNodeDesc::container()
                                .column()
                                .absolute()
                                .bounds(0.0, 0.0, 120.0, 80.0)
                                .fill_rgba([0x10, 0x18, 0x20, 0xFF]),
                            |v| {
                                // 首次光栅化此前从未出现过的文字，验证光栅化前 glyph_cache 强制 flush。
                                v.text(
                                    RICH_SANDBOX_TEXT_KEY,
                                    "QWXYZ-1751",
                                    unbound_text::TextStyle::sized(16.0),
                                );
                                // 带文字按钮 + 主 AssetHub 已就绪红色外部纹理，验证图集与外部槽位同帧可用。
                                v.button(
                                    RICH_SANDBOX_BTN_KEY,
                                    ButtonDesc::new(
                                        Rect::new(4.0, 26.0, 72.0, 26.0),
                                        "Action",
                                    ),
                                );
                                v.image_external_with(
                                    RICH_SANDBOX_EXT_KEY,
                                    ExternalTextureDesc::sharp(
                                        existing,
                                        Vec2::new(28.0, 24.0),
                                        ObjectFit::Fill,
                                    ),
                                );
                            },
                        );
                    },
                )
                .expect("managed sandbox capture")
                .expect("sandbox texture");
            assert_eq!(tex.physical_size(), (120, 80));
            let rt = ctx.runtime_mut();
            rt.state_mut().sandbox_saw_existing_ready = saw_ready;
            rt.state_mut().sandbox_polluted_handle = polluted;
            let handle = rt.state().preview_handle.expect("bound preview handle");
            assert!(rt.asset_hub_mut().overwrite_shared_snapshot_texture(handle, tex));
            rt.state_mut().stage = 0;
            return DirtyFlags::NONE;
        }
        DirtyFlags::NONE
    });

    // Stage 1：通过受管上下文捕获蓝色子树并首次绑定；绑定提交后应可靠唤醒重绘并在下一帧渲染蓝色真像素。
    harness.runtime_mut().state_mut().stage = 1;
    let _ = harness.render_frame(0.016).expect("stage 1 bind frame");
    let img1 = harness.render_frame(0.016).expect("stage 1 present frame");
    let mut blue_pixels = 0usize;
    let total_preview_pixels = 100usize * 60usize;
    for y in 30..90 {
        for x in 150..250 {
            let [r, _g, b, a] = img1.pixel(x, y);
            if a > 200 && b > 120 && b > r.saturating_add(50) {
                blue_pixels += 1;
            }
        }
    }
    assert!(
        blue_pixels * 100 / total_preview_pixels >= 80,
        "subtree snapshot preview must render real blue pixels, got {blue_pixels}/{total_preview_pixels} (src={:?}, dst={:?})",
        img1.pixel(60, 40),
        img1.pixel(200, 60),
    );

    let handle = harness
        .runtime()
        .state()
        .preview_handle
        .expect("preview handle");
    let slot_before = harness
        .runtime()
        .asset_hub()
        .external_texture_slot(handle)
        .expect("initial slot")
        .0;

    // 稳态帧
    let _ = harness.render_frame(0.016).expect("steady frame before stage 2");

    // Stage 2：通过受管上下文执行沙盒捕获 + 原位覆写。
    let prev_tier1 = harness.runtime().tier1_zero_layout_frames();
    harness.runtime_mut().state_mut().stage = 2;
    let img2 = harness.render_frame(0.016).expect("stage 2 sandbox frame");

    assert!(
        harness.runtime().state().sandbox_saw_existing_ready,
        "sandbox ViewBuilder must see main AssetHub ready external texture"
    );
    let polluted = harness
        .runtime()
        .state()
        .sandbox_polluted_handle
        .expect("polluted handle recorded");
    assert_eq!(
        harness.runtime().asset_hub().external_texture_state(polluted),
        None,
        "sandbox writes must never pollute main AssetHub"
    );

    // 验证原位覆写保持 Bindless 槽位不变、CPU 命中 Tier1ZeroLayout 且 GPU 命中局部脏区。
    let slot_after = harness
        .runtime()
        .asset_hub()
        .external_texture_slot(handle)
        .expect("slot after overwrite")
        .0;
    assert_eq!(slot_after, slot_before);
    assert_eq!(
        harness.runtime().last_cpu_redraw_tier(),
        CpuRedrawTier::Tier1ZeroLayout
    );
    assert!(harness.runtime().tier1_zero_layout_frames() > prev_tier1);
    let damage = harness
        .last_gpu_render_damage()
        .expect("in-place sandbox overwrite must hit partial GPU redraw");
    assert!(!damage.is_empty());

    // 真像素校验：预览区内应出现深色背景（不再是蓝色）以及非背景的亮色文字/控件/红色纹理像素。
    let mut non_blue_dark_bg = 0usize;
    let mut bright_foreground = 0usize;
    for y in 22..98 {
        for x in 142..258 {
            let [r, g, b, a] = img2.pixel(x, y);
            if a > 200 && r < 45 && g < 55 && b < 65 {
                non_blue_dark_bg += 1;
            }
            if a > 200 && (r > 90 || g > 90 || b > 110) {
                bright_foreground += 1;
            }
        }
    }
    assert!(
        non_blue_dark_bg > 1500,
        "sandbox background must replace previous blue subtree, got {non_blue_dark_bg}"
    );
    assert!(
        bright_foreground > 120,
        "sandbox newly rasterized glyphs/widgets/external texture must render non-blank foreground pixels, got {bright_foreground}"
    );
}

const TOOLTIP_ANCHOR_KEY: u64 = 8301;
const TOOLTIP_OVERLAY_KEY: u64 = 8302;
const TOOLTIP_LOW_Z_CHILD_KEY: u64 = 8303;
const VSTRIP_KEY: u64 = 8310;
const VSTRIP_GROUP_KEY: u64 = 8311;
const FLYOUT_TIP_CHILD_KEY: u64 = 8312;

struct TooltipAndFlyoutState {
    show_rich_tooltip: bool,
    open_vstrip_flyout: bool,
}

struct TooltipAndFlyoutApp;

impl Application for TooltipAndFlyoutApp {
    type State = TooltipAndFlyoutState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        TooltipAndFlyoutState {
            show_rich_tooltip: true,
            open_vstrip_flyout: false,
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

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        if state.show_rich_tooltip {
            view.container(
                TOOLTIP_ANCHOR_KEY,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(20.0, 20.0, 80.0, 28.0)
                    .fill_rgba([0x40, 0x40, 0x40, 0xFF]),
                |_v| {},
            );
            let desc = unbound_widgets::TooltipDesc::new(
                Rect::new(20.0, 20.0, 80.0, 28.0),
                Rect::new(0.0, 0.0, 320.0, 240.0),
                Vec2::new(120.0, 64.0),
            );
            view.tooltip_with(TOOLTIP_OVERLAY_KEY, TOOLTIP_ANCHOR_KEY, desc, |tip| {
                // 低 z（z = 0）鲜红子容器：若 tooltip 外壳固定 overlay_z + 100 则会被完整遮挡。
                tip.container(
                    TOOLTIP_LOW_Z_CHILD_KEY,
                    RawNodeDesc::container()
                        .size(96.0, 44.0)
                        .fill_rgba([0xE5, 0x20, 0x20, 0xFF]),
                    |_c| {},
                );
            });
        }
        if state.open_vstrip_flyout {
            let mut item1 = unbound_widgets::WorkspaceTabVisualItem::new(1, "Tab Alpha");
            item1.active = true;
            let items = vec![
                item1,
                unbound_widgets::WorkspaceTabVisualItem::new(2, "Tab Beta"),
            ];
            let mut widget =
                unbound_widgets::VerticalTabStripWidget::new(VSTRIP_GROUP_KEY, items);
            widget.collapsed = true;
            widget.is_pinned = false;
            widget.hover_flyout_open = true;
            widget.flyout_width = 200.0;
            view.add_with_layout(
                VSTRIP_KEY,
                RawNodeDesc::container()
                    .absolute()
                    .bounds(0.0, 0.0, 48.0, 220.0),
                widget,
            );
            let tab_anchor = workspace_tab_card_node(VSTRIP_GROUP_KEY, 1);
            let tip_desc = unbound_widgets::TooltipDesc::new(
                Rect::new(8.0, 48.0, 180.0, 32.0),
                Rect::new(0.0, 0.0, 320.0, 240.0),
                Vec2::new(100.0, 48.0),
            )
            .with_delay_ms(0.0);
            let _ = view.tooltip_for_with(tab_anchor, tip_desc, |tip| {
                tip.container(
                    FLYOUT_TIP_CHILD_KEY,
                    RawNodeDesc::container()
                        .size(80.0, 32.0)
                        .fill_rgba([0x20, 0xD0, 0x40, 0xFF]),
                    |_c| {},
                );
            });
        }
    }
}

#[test]
fn tooltip_shell_does_not_occlude_low_z_child_and_collapsed_vertical_flyout_allows_anchor_tooltip()
{
    let Ok(mut harness) = OffscreenTestHarness::try_new(TooltipAndFlyoutApp, 320, 240) else {
        return;
    };

    // 1. 验证 tooltip_with 中 z = 0 的鲜红自定义子内容清晰呈现在外壳之上。
    let img = harness.render_frame(0.016).expect("tooltip frame");
    let mut red_pixels = 0usize;
    for y in 0..240 {
        for x in 0..320 {
            let [r, g, b, a] = img.pixel(x, y);
            if a > 200 && r > 180 && g < 80 && b < 80 {
                red_pixels += 1;
            }
        }
    }
    assert!(
        red_pixels > 1500,
        "tooltip_with low-z child must not be occluded by tooltip shell, got {red_pixels} red pixels"
    );

    // 2. 验证折叠垂直标签栏展开浮层存在时，悬停浮层内合法标签锚点可正常触发托管富内容提示（亮绿像素可见）。
    harness.runtime_mut().state_mut().show_rich_tooltip = false;
    harness.runtime_mut().state_mut().open_vstrip_flyout = true;
    harness.runtime_mut().context_mut().window_focused = true;
    harness.runtime_mut().invalidate();
    let _ = harness.render_frame(0.016).expect("vstrip flyout frame");

    let flyout_key = unbound_widgets::vertical_tab_flyout_overlay_node(VSTRIP_GROUP_KEY);
    let tab_anchor = workspace_tab_card_node(VSTRIP_GROUP_KEY, 1);
    let entry = unbound_widgets::overlay::OverlayEntry::popover(
        flyout_key,
        VSTRIP_KEY,
        Rect::new(0.0, 0.0, 200.0, 220.0),
    );
    let _ = harness.runtime_mut().open_overlay(entry);
    let tab_rect = harness
        .runtime()
        .widget_rect(tab_anchor)
        .unwrap_or_else(|| Rect::new(12.0, 48.0, 160.0, 32.0));
    let _ = harness.runtime_mut().pointer_move(Vec2::new(
        tab_rect.origin.x + tab_rect.width() * 0.5,
        tab_rect.origin.y + tab_rect.height() * 0.5,
    ));
    let img_flyout_tip = harness.render_frame(0.016).expect("flyout tooltip frame");
    let mut green_pixels = 0usize;
    for y in 0..240 {
        for x in 0..320 {
            let [r, g, b, a] = img_flyout_tip.pixel(x, y);
            if a > 200 && g > 170 && r < 90 && b < 110 {
                green_pixels += 1;
            }
        }
    }
    assert!(
        green_pixels > 800,
        "managed tooltip anchored inside collapsed vertical tab strip flyout must render visibly, got {green_pixels} green pixels"
    );
}
