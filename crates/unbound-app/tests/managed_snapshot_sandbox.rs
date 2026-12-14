//! 托管 `ExternalTextureHandle` 原位覆写、纯 `PAINT` 局部脏区与只读隔离离屏沙盒集成测试（ADR-0115）。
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
