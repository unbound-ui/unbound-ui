//! 有界布局后收敛（`on_after_layout`）与 BC7 压缩资产 GPU 可采样就绪态契约回归测试。

use unbound_app::prelude::*;
use unbound_app::{
    AtlasPageId, CompressedPixelFormat, CompressedTextureCapabilities, CompressedTexturePayload,
    UploadPacingBudget,
};
use unbound_asset::AssetId;
use unbound_gpu::PrimType;
use unbound_gpu::device::CompressedTextureBackend;

const KEY_CONTENT_PANE: u64 = 0x7001_0001;
const KEY_GRID_CARD_BASE: u64 = 0x7001_1000;

struct AdaptiveGridState {
    observed_width: f32,
    columns: usize,
    view_calls: usize,
    after_layout_calls: usize,
    force_oscillate: bool,
}

struct AdaptiveGridApp;

impl Application for AdaptiveGridApp {
    type State = AdaptiveGridState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AdaptiveGridState {
            observed_width: 0.0,
            columns: 2,
            view_calls: 0,
            after_layout_calls: 0,
            force_oscillate: false,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let cols = state.columns.max(1);
        let vp = view.viewport_rect();
        let root_desc = RawNodeDesc::container()
            .row()
            .width(Dim::px(vp.width()))
            .height(Dim::px(vp.height()));
        view.container(0x7001_0000, root_desc, |row| {
            // 固定 200dp 侧栏，右侧弹性内容区随窗口尺寸变化
            let mut sidebar = RawNodeDesc::container()
                .width(Dim::px(200.0))
                .height(Dim::percent(1.0));
            sidebar.flex_shrink = 0.0;
            row.container(0x7001_0002, sidebar, |_| {});

            let mut content = RawNodeDesc::container()
                .row()
                .flex_grow(1.0)
                .height(Dim::percent(1.0));
            content.min_width = Dim::px(0.0);
            row.container(KEY_CONTENT_PANE, content, |pane| {
                for i in 0..cols {
                    let card = RawNodeDesc::container()
                        .width(Dim::px(100.0))
                        .height(Dim::px(100.0));
                    pane.container(KEY_GRID_CARD_BASE + i as u64, card, |_| {});
                }
            });
        });
    }

    fn on_after_layout(
        &mut self,
        state: &mut Self::State,
        layout: &LayoutQuery<'_>,
        _ctx: &mut AppContext,
    ) -> DirtyFlags {
        state.after_layout_calls += 1;
        if state.force_oscillate {
            state.columns = if state.columns == 2 { 3 } else { 2 };
            return DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
        if let Some(rect) = layout.widget_rect(KEY_CONTENT_PANE) {
            let new_w = rect.width();
            if (new_w - state.observed_width).abs() > 1.0 {
                state.observed_width = new_w;
                state.columns = ((new_w / 100.0).floor() as usize).max(1);
                return DirtyFlags::LAYOUT | DirtyFlags::PAINT;
            }
        }
        DirtyFlags::NONE
    }
}

#[test]
fn single_shot_resize_converges_in_same_frame_without_lag() {
    let mut rt = AppRuntime::new(AdaptiveGridApp, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);
    // 600 - 200 侧栏 = 400dp -> 4 列，首帧即通过 on_after_layout 同帧收敛
    assert!((rt.state().observed_width - 400.0).abs() < 1.0);
    assert_eq!(rt.state().columns, 4);
    assert!(rt.widget_rect(KEY_GRID_CARD_BASE + 3).is_some());

    // 模拟单次窗口最大化跳变（600 -> 1600），仅执行 1 帧必须同帧收敛至 14 列
    let _ = rt.sync_physical_viewport(Vec2::new(1600.0, 900.0), 1.0);
    let _ = rt.frame(0.0);
    assert!((rt.state().observed_width - 1400.0).abs() < 1.0);
    assert_eq!(rt.state().columns, 14);
    assert!(
        rt.widget_rect(KEY_GRID_CARD_BASE + 13).is_some(),
        "maximized grid must mount 14th card in the exact same frame"
    );
}

#[test]
fn on_after_layout_is_strictly_capped_at_one_convergence_pass_per_frame() {
    let mut rt = AppRuntime::new(AdaptiveGridApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);
    rt.state_mut().force_oscillate = true;
    rt.state_mut().after_layout_calls = 0;
    rt.state_mut().view_calls = 0;

    let _ = rt.sync_physical_viewport(Vec2::new(1000.0, 600.0), 1.0);
    let _ = rt.frame(0.0);
    // 每帧 on_after_layout 最多触发 1 次（禁止震荡死循环）
    assert_eq!(rt.state().after_layout_calls, 1);
}

#[test]
fn bc7_asset_readiness_lifecycle_and_newly_ready_notifications() {
    let mut hub = unbound_app::AssetHub::new();
    hub.set_bc7_gpu_backed(true);
    hub.set_bc7_capabilities(CompressedTextureCapabilities {
        supports_bc7: true,
        active_backend: CompressedTextureBackend::NativeBc7,
    });
    hub.set_bc7_upload_pacing(UploadPacingBudget::default());

    assert_eq!(
        hub.bc7_asset_state(AssetId(9999)),
        CompressedAssetState::Missing
    );
    assert!(!hub.is_bc7_ready(AssetId(9999)));

    let payload =
        CompressedTexturePayload::new(CompressedPixelFormat::Bc7Unorm, 64, 64, vec![0u8; 64 * 64])
            .expect("valid bc7 payload");
    let id = hub
        .submit_compressed_bc7(payload)
        .expect("enqueue bc7 payload");

    // 1) 刚入队尚未 poll：处于 Queued，不可采样
    assert_eq!(hub.bc7_asset_state(id), CompressedAssetState::Queued);
    assert!(!hub.is_bc7_ready(id));
    assert!(hub.take_newly_ready_bc7_assets().is_empty());

    // 2) poll 后分配到新图集页，但 GPU 尚未回写 Bindless 槽位：处于 PendingGpu
    let mut text = unbound_text::TextEngine::new();
    let _ = hub.poll(&mut text);
    assert_eq!(hub.bc7_asset_state(id), CompressedAssetState::PendingGpu);
    assert!(!hub.is_bc7_ready(id));
    assert!(hub.take_newly_ready_bc7_assets().is_empty());

    // 3) GPU 回写图集页 Bindless 槽位后：进入 Ready，并出现在 newly_ready 通知队列
    let ops = hub.take_bc7_ops();
    let page_id = ops
        .iter()
        .find_map(|op| match op {
            unbound_app::Bc7GpuOp::CreateAtlasPage { page_id } => Some(*page_id),
            _ => None,
        })
        .unwrap_or(AtlasPageId(0));
    hub.commit_bc7_page_slot(page_id, Ok(48));

    assert_eq!(hub.bc7_asset_state(id), CompressedAssetState::Ready);
    assert!(hub.is_bc7_ready(id));
    assert_eq!(hub.take_newly_ready_bc7_assets(), vec![id]);
    assert!(hub.take_newly_ready_bc7_assets().is_empty());

    // 4) 设备恢复清空图集页后：退化为 Evicted
    hub.invalidate_all_bc7_pages();
    assert_eq!(hub.bc7_asset_state(id), CompressedAssetState::Evicted);
    assert!(!hub.is_bc7_ready(id));
}

#[test]
fn image_desc_without_placeholder_emits_no_sunken_quad_for_unready_asset() {
    let hub = unbound_app::AssetHub::new();
    let desc = ImageDesc::new(
        Rect::new(0.0, 0.0, 128.0, 128.0),
        Vec2::new(128.0, 128.0),
        0,
    )
    .with_asset(AssetId(4242))
    .without_placeholder();

    let out = unbound_widgets::emit_image_with_assets(1, &desc, ControlState::default(), &hub);
    assert!(
        out.primitives.is_empty(),
        "without_placeholder must not emit dark RoundedRect when asset is unresolved"
    );
    assert!(
        !out.primitives
            .iter()
            .any(|p| p.prim_type() == PrimType::Image),
        "unresolved asset must not emit Image primitive"
    );
}
