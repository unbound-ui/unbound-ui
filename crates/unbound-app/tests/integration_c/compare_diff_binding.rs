//! `CompareSecondarySource` 跨源双纹理对比绑定、句柄安全降级、脏区重绘与 Facade 透传集成测试（ADR-0144，工单 #2189）。
//!
//! 覆盖：
//! 1. 静图 vs 静图（含 HDR 线性浮点自动口径升级）、静图 vs 视频（含副源可见保活防 LRU 驱逐）、
//!    视频 vs 静图、视频 vs 视频四类主副组合；
//! 2. 无效、未就绪（PendingFirstFrame）、被驱逐与已释放副句柄安全降级；
//! 3. 对比参数变更与副源原地更新触发脏区重绘；
//! 4. Facade `UiCanvas` -> `ViewBuilder::push_with_compare_diff` 主载荷与浮层载荷索引重定位透传；
//! 5. 基于 `OffscreenTestHarness` 的真实 Vulkan 离屏跨源对比像素回读与降级验收。

use unbound_app::prelude::*;
use unbound_app::{
    CompareColorMap, CompareDiffBinding, CompareDiffOp, CompareDiffParams, CompareMode,
    CompareSecondarySource, ExternalTextureDesc, ExternalTextureFormat, ExternalTextureHandle,
    HdrChannelMode, IMAGE_FLAG_COMPARE_DIFF, ManagedExternalTextureDesc, VideoSurfaceDesc,
    VideoSurfaceHandle, evaluate_compare_texels,
};
use unbound_asset::{VideoColorSpace, VideoFramePayload, VideoPixelFormat};
use unbound_gpu::data::{GpuPayload, ImageChannelMask, PrimType};
use unbound_math::Vec2;
use unbound_widgets::{ObjectFit, OverlaySurface, WidgetOutput};

const ROOT_KEY: u64 = 0x2189_0001;
const EXT_WIDGET_KEY: u64 = 0x2189_0002;
const VIDEO_WIDGET_KEY: u64 = 0x2189_0003;

/// 构造合法的紧凑 NV12 测试视频帧。
fn make_nv12_frame(width: u32, height: u32, pts_us: i64, fill: u8) -> VideoFramePayload {
    let bytes = VideoPixelFormat::Nv12.estimated_source_vram_bytes(width, height) as usize;
    VideoFramePayload::from_nv12(
        width,
        height,
        VideoColorSpace::bt709_limited(),
        pts_us,
        vec![fill; bytes],
    )
    .expect("valid nv12 frame")
}

#[derive(Default)]
struct CrossMediaCompareState {
    ext_primary: Option<ExternalTextureHandle>,
    ext_binding: Option<CompareDiffBinding>,
    video_primary: Option<VideoSurfaceHandle>,
    video_binding: Option<CompareDiffBinding>,
}

struct CrossMediaCompareApp;

impl Application for CrossMediaCompareApp {
    type State = CrossMediaCompareState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CrossMediaCompareState::default()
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
            ROOT_KEY,
            RawNodeDesc::container().size(640.0, 480.0),
            |ui| {
                if let Some(ext) = state.ext_primary {
                    let desc =
                        ExternalTextureDesc::sharp(ext, Vec2::new(240.0, 160.0), ObjectFit::Fill)
                            .compare_diff(state.ext_binding);
                    ui.image_external_with(EXT_WIDGET_KEY, desc);
                }
                if let Some(video) = state.video_primary {
                    let desc = VideoSurfaceDesc::new(video, Vec2::new(240.0, 160.0))
                        .compare_diff(state.video_binding);
                    ui.video_surface(VIDEO_WIDGET_KEY, desc);
                }
            },
        );
    }
}

/// 场景 1：完整验证四类主副组合（静图 vs 静图含 HDR 自动线性口径、静图 vs 视频保活、视频 vs 静图、视频 vs 视频）。
#[test]
fn compare_secondary_source_all_four_media_combinations_resolve_slots_and_linear_flags() {
    let mut rt = AppRuntime::new(CrossMediaCompareApp, Vec2::new(640.0, 480.0));

    let sdr_a = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, false, vec![200u8; 8 * 8 * 4]);
    let sdr_b = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, false, vec![80u8; 8 * 8 * 4]);
    let hdr_desc =
        ManagedExternalTextureDesc::new_with_format(4, 4, ExternalTextureFormat::Rgba16Float);
    let hdr_b = rt
        .asset_hub_mut()
        .upload_external_texture(hdr_desc, vec![0u8; 4 * 4 * 8]);
    let video_a = rt.asset_hub_mut().create_video_surface();
    let video_b = rt.asset_hub_mut().create_video_surface();

    rt.asset_hub_mut()
        .commit_external_texture_slot(sdr_a, Ok(101));
    rt.asset_hub_mut()
        .commit_external_texture_slot(sdr_b, Ok(102));
    rt.asset_hub_mut()
        .commit_external_texture_slot(hdr_b, Ok(103));
    let _ = rt.asset_hub_mut().commit_video_surface_slot(
        video_a,
        201,
        320,
        180,
        VideoPixelFormat::Nv12,
        320 * 180 * 4,
    );
    let _ = rt.asset_hub_mut().commit_video_surface_slot(
        video_b,
        202,
        320,
        180,
        VideoPixelFormat::Nv12,
        320 * 180 * 4,
    );

    let base_diff = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Turbo,
        channel_mode: HdrChannelMode::Rgb,
        gain_ev: 2.0,
        ..CompareDiffParams::default()
    };

    // 1.1 静图(SDR) vs 静图(SDR) + 视频 vs 视频
    rt.state_mut().ext_primary = Some(sdr_a);
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(sdr_b),
        base_diff,
    ));
    rt.state_mut().video_primary = Some(video_a);
    rt.state_mut().video_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::VideoSurface(video_b),
        CompareDiffParams {
            mode: CompareMode::Wipe,
            split_or_alpha: 0.4,
            ..CompareDiffParams::default()
        },
    ));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.compare_diff_params().len(), 2);
    assert_eq!(rt.compare_diff_params()[0], base_diff.to_gpu_params(102));
    assert_eq!(rt.compare_diff_params()[1].second_texture_slot, 202);
    assert_eq!(
        rt.compare_diff_params()[1].mode,
        CompareMode::Wipe.to_gpu_u32()
    );
    let flagged_indices: Vec<u32> = rt
        .scene()
        .payloads
        .iter()
        .filter_map(GpuPayload::image_compare_diff_idx)
        .collect();
    assert_eq!(flagged_indices, vec![0, 1]);

    // 1.2 静图(SDR) vs HDR(Rgba16Float)：自动将 second_linear_source 与 linear_diff_space 升级为 true
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(hdr_b),
        base_diff,
    ));
    rt.state_mut().video_primary = None;
    rt.state_mut().video_binding = None;
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.compare_diff_params().len(), 1);
    let mut expected_hdr_params = base_diff;
    expected_hdr_params.second_linear_source = true;
    expected_hdr_params.linear_diff_space = true;
    assert_eq!(
        rt.compare_diff_params()[0],
        expected_hdr_params.to_gpu_params(103)
    );

    // 1.3 静图 vs 视频（副源仅作为对比副纹理引用，必须标记本帧可见、不被收紧预算误驱逐）+ 视频 vs 静图
    rt.asset_hub_mut().set_video_vram_budget_bytes(1024);
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::VideoSurface(video_b),
        base_diff,
    ));
    rt.state_mut().video_primary = Some(video_a);
    rt.state_mut().video_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(sdr_b),
        CompareDiffParams {
            mode: CompareMode::Blend,
            split_or_alpha: 0.3,
            ..CompareDiffParams::default()
        },
    ));
    rt.invalidate();
    let report = rt.frame(1.0 / 60.0);
    assert_eq!(
        report.video_eviction_count, 0,
        "secondary video surface referenced by CompareDiffBinding must be kept alive"
    );
    assert_eq!(rt.compare_diff_params().len(), 2);
    assert_eq!(rt.compare_diff_params()[0].second_texture_slot, 202);
    assert_eq!(rt.compare_diff_params()[1].second_texture_slot, 102);
}

/// 场景 2：无效、未就绪（PendingFirstFrame）及已释放副句柄安全降级，零 panic 且零野槽位引用。
#[test]
fn compare_secondary_source_invalid_pending_and_released_handles_degrade_safely() {
    let mut rt = AppRuntime::new(CrossMediaCompareApp, Vec2::new(640.0, 480.0));

    let ext_a = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, false, vec![180u8; 8 * 8 * 4]);
    let ext_b = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, false, vec![90u8; 8 * 8 * 4]);
    let video_a = rt.asset_hub_mut().create_video_surface();
    let video_pending = rt.asset_hub_mut().create_video_surface();
    let video_b = rt.asset_hub_mut().create_video_surface();

    rt.asset_hub_mut()
        .commit_external_texture_slot(ext_a, Ok(111));
    rt.asset_hub_mut()
        .commit_external_texture_slot(ext_b, Ok(112));
    let _ = rt.asset_hub_mut().commit_video_surface_slot(
        video_a,
        211,
        320,
        180,
        VideoPixelFormat::Nv12,
        320 * 180 * 4,
    );
    let _ = rt.asset_hub_mut().commit_video_surface_slot(
        video_b,
        212,
        320,
        180,
        VideoPixelFormat::Nv12,
        320 * 180 * 4,
    );

    let params = CompareDiffParams::default();
    rt.state_mut().ext_primary = Some(ext_a);
    rt.state_mut().video_primary = Some(video_a);

    // 2.1 无效外部纹理句柄 + PendingFirstFrame 视频句柄 -> 双双安全降级
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(ExternalTextureHandle(999_999)),
        params,
    ));
    rt.state_mut().video_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::VideoSurface(video_pending),
        params,
    ));
    let _ = rt.frame(1.0 / 60.0);
    assert!(rt.compare_diff_params().is_empty());
    assert!(
        rt.scene()
            .payloads
            .iter()
            .all(|pl| (pl.flags & IMAGE_FLAG_COMPARE_DIFF) == 0)
    );
    assert_eq!(
        rt.scene()
            .primitives
            .iter()
            .filter(|p| p.prim_type() == PrimType::Image)
            .count(),
        2,
        "primary images must still emit normally when secondary handle degrades"
    );

    // 2.2 先绑定有效副源确认生效，再释放外部纹理与视频副源验证平滑降级与清空
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::VideoSurface(video_b),
        params,
    ));
    rt.state_mut().video_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(ext_b),
        params,
    ));
    rt.invalidate();
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.compare_diff_params().len(), 2);

    rt.asset_hub_mut().release_external_texture(ext_b);
    rt.asset_hub_mut().release_video_surface(video_b);
    rt.invalidate();
    let report = rt.frame(1.0 / 60.0);
    assert!(report.aux_changed);
    assert!(rt.compare_diff_params().is_empty());
    assert!(
        rt.scene()
            .payloads
            .iter()
            .all(|pl| !pl.image_has_compare_diff())
    );
}

/// 场景 3：参数变更与副源外部纹理原地更新触发脏区重绘，稳定帧无虚假脏区。
#[test]
fn compare_diff_params_change_and_secondary_inplace_update_trigger_dirty_redraw() {
    let mut rt = AppRuntime::new(CrossMediaCompareApp, Vec2::new(640.0, 480.0));

    let ext_a = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, false, vec![200u8; 8 * 8 * 4]);
    let ext_b = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, false, vec![40u8; 8 * 8 * 4]);
    rt.asset_hub_mut()
        .commit_external_texture_slot(ext_a, Ok(121));
    rt.asset_hub_mut()
        .commit_external_texture_slot(ext_b, Ok(122));

    let mut params = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Grayscale,
        gain_ev: 1.0,
        ..CompareDiffParams::default()
    };
    rt.state_mut().ext_primary = Some(ext_a);
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(ext_b),
        params,
    ));
    let _ = rt.frame(1.0 / 60.0);

    // 稳定帧：无参数变动时 aux_changed 为 false。
    rt.invalidate_paint();
    let stable = rt.frame(1.0 / 60.0);
    assert!(!stable.aux_changed);

    // 仅调整对比参数（gain_ev）：必须触发 aux_changed 且整帧重绘（damage_rect == None）。
    params.gain_ev = 4.0;
    rt.state_mut().ext_binding = Some(CompareDiffBinding::new(
        CompareSecondarySource::ExternalTexture(ext_b),
        params,
    ));
    rt.invalidate_paint();
    let param_dirty = rt.frame(1.0 / 60.0);
    assert!(param_dirty.aux_changed);
    assert!(param_dirty.damage_rect.is_none());

    // 再次稳定一帧，再原地更新副纹理像素：必须触发命中主图元矩形的局部脏区。
    rt.invalidate_paint();
    let _ = rt.frame(1.0 / 60.0);
    assert!(
        rt.asset_hub_mut()
            .update_external_rgba8(ext_b, 8, 8, vec![120u8; 8 * 8 * 4])
    );
    rt.invalidate_paint();
    let inplace_dirty = rt.frame(1.0 / 60.0);
    assert!(
        inplace_dirty.damage_rect.is_some(),
        "in-place update of secondary external texture must mark primary image rect as damaged"
    );

    // 关闭对比绑定：必须触发 aux_changed 并清空对比参数表。
    rt.state_mut().ext_binding = None;
    rt.invalidate_paint();
    let clear_report = rt.frame(1.0 / 60.0);
    assert!(clear_report.aux_changed);
    assert!(rt.compare_diff_params().is_empty());
}

/// 场景 4：Facade `UiCanvas` 透传契约（`ViewBuilder::push_with_compare_diff` 主载荷与浮层载荷索引重定位）。
#[test]
fn facade_view_builder_compare_diff_passthrough_rebases_main_and_overlay_payloads() {
    struct FacadePassthroughApp;

    impl Application for FacadePassthroughApp {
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
            let p0 = CompareDiffParams {
                mode: CompareMode::Diff,
                diff_op: CompareDiffOp::Signed,
                color_map: CompareColorMap::PosNeg,
                ..CompareDiffParams::default()
            }
            .to_gpu_params(51);
            let p1 = CompareDiffParams {
                mode: CompareMode::Wipe,
                split_or_alpha: 0.6,
                ..CompareDiffParams::default()
            }
            .to_gpu_params(52);
            let p2 = CompareDiffParams {
                mode: CompareMode::Checkerboard,
                checker_size: 12.0,
                ..CompareDiffParams::default()
            }
            .to_gpu_params(53);

            // 第一批 Facade 画布输出（局部索引 0）。
            let mut out_first = WidgetOutput::default();
            out_first.payloads.push(
                GpuPayload::image_with_channel(
                    [0.0, 0.0],
                    [1.0, 1.0],
                    ImageChannelMask::Rgba,
                    true,
                )
                .with_compare_diff_idx(0),
            );
            ui.push_with_compare_diff(0x2189_1001, out_first, vec![p0]);

            // 第二批 Facade 画布输出（局部索引 0 在主载荷，局部索引 1 在浮层载荷），重定位后应为 1 和 2。
            let mut out_second = WidgetOutput::default();
            out_second.payloads.push(
                GpuPayload::image_with_channel(
                    [0.0, 0.0],
                    [1.0, 1.0],
                    ImageChannelMask::Rgba,
                    true,
                )
                .with_compare_diff_idx(0),
            );
            let mut overlay = OverlaySurface::default();
            overlay.payloads.push(
                GpuPayload::image_with_channel(
                    [0.0, 0.0],
                    [1.0, 1.0],
                    ImageChannelMask::Rgba,
                    true,
                )
                .with_compare_diff_idx(1),
            );
            out_second.overlays.push(overlay);
            ui.push_with_compare_diff(0x2189_1002, out_second, vec![p1, p2]);
        }
    }

    let mut rt = AppRuntime::new(FacadePassthroughApp, Vec2::new(320.0, 240.0));
    let _ = rt.frame(1.0 / 60.0);
    assert_eq!(rt.compare_diff_params().len(), 3);
    assert_eq!(rt.compare_diff_params()[0].second_texture_slot, 51);
    assert_eq!(rt.compare_diff_params()[1].second_texture_slot, 52);
    assert_eq!(rt.compare_diff_params()[2].second_texture_slot, 53);

    let rebased_indices: Vec<u32> = rt
        .scene()
        .payloads
        .iter()
        .filter_map(GpuPayload::image_compare_diff_idx)
        .collect();
    assert_eq!(rebased_indices, vec![0, 1, 2]);
}

/// 场景 5：通过 `OffscreenTestHarness` 端到端执行真实 Vulkan 离屏双纹理对比渲染（静图 vs 静图、静图 vs 视频、释放降级）。
#[test]
fn offscreen_cross_media_compare_diff_renders_pixels_and_degrades_on_release() {
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};

    #[derive(Default)]
    struct OffscreenCompareState {
        initialized: bool,
        ext_a: Option<ExternalTextureHandle>,
        ext_b: Option<ExternalTextureHandle>,
        video_b: Option<VideoSurfaceHandle>,
        binding: Option<CompareDiffBinding>,
    }

    struct OffscreenCompareApp;

    impl Application for OffscreenCompareApp {
        type State = OffscreenCompareState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            OffscreenCompareState::default()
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
                0x2189_2001,
                RawNodeDesc::container().size(128.0, 128.0),
                |ui| {
                    if let Some(ext_a) = state.ext_a {
                        let desc = ExternalTextureDesc::sharp(
                            ext_a,
                            Vec2::new(128.0, 128.0),
                            ObjectFit::Fill,
                        )
                        .with_filter(ExternalTextureFilter::Nearest)
                        .compare_diff(state.binding);
                        ui.image_external_with(0x2189_2002, desc);
                    }
                },
            );
        }
    }

    let diff_params = CompareDiffParams {
        mode: CompareMode::Diff,
        diff_op: CompareDiffOp::Abs,
        color_map: CompareColorMap::Grayscale,
        channel_mode: HdrChannelMode::Rgb,
        ..CompareDiffParams::default()
    };

    let mut harness = match OffscreenTestHarness::try_new(OffscreenCompareApp, 128, 128) {
        Ok(h) => h.with_on_before_render(move |rt| {
            if !rt.state().initialized {
                let mut red_px = Vec::with_capacity(8 * 8 * 4);
                let mut blue_px = Vec::with_capacity(8 * 8 * 4);
                for _ in 0..64 {
                    red_px.extend_from_slice(&[220u8, 40, 40, 255]);
                    blue_px.extend_from_slice(&[40u8, 40, 220, 255]);
                }
                let ext_a = rt
                    .asset_hub_mut()
                    .upload_external_rgba8(8, 8, false, red_px);
                let ext_b = rt
                    .asset_hub_mut()
                    .upload_external_rgba8(8, 8, false, blue_px);
                let video_b = rt.asset_hub_mut().create_video_surface();
                rt.asset_hub_mut()
                    .submit_video_frame(video_b, make_nv12_frame(16, 16, 1_000, 128))
                    .expect("submit video frame");
                rt.state_mut().ext_a = Some(ext_a);
                rt.state_mut().ext_b = Some(ext_b);
                rt.state_mut().video_b = Some(video_b);
                rt.state_mut().binding = Some(CompareDiffBinding::new(
                    CompareSecondarySource::ExternalTexture(ext_b),
                    diff_params,
                ));
                rt.state_mut().initialized = true;
                rt.invalidate();
            }
        }),
        Err(OffscreenInitError::NoVulkanDevice(reason)) => {
            eprintln!("skipping offscreen compare_diff_binding test: {reason}");
            return;
        }
        Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
    };

    // 1. 静图(红) vs 静图(蓝) Abs + Grayscale：最大通道差 |220 - 40| / 255 = 180 / 255，中心像素应约 [180, 180, 180, 255]。
    let img_diff = harness
        .render_frame(1.0 / 60.0)
        .expect("render static vs static compare diff");
    let center_diff = img_diff.pixel(64, 64);
    let expected = evaluate_compare_texels(
        [220.0 / 255.0, 40.0 / 255.0, 40.0 / 255.0, 1.0],
        Some([40.0 / 255.0, 40.0 / 255.0, 220.0 / 255.0, 1.0]),
        [0.5, 0.5],
        [64.5, 64.5],
        &diff_params,
    );
    let exp_u8 = [
        (expected[0] * 255.0).round() as u8,
        (expected[1] * 255.0).round() as u8,
        (expected[2] * 255.0).round() as u8,
        255u8,
    ];
    for ch in 0..4 {
        assert!(
            center_diff[ch].abs_diff(exp_u8[ch]) <= 2,
            "static vs static diff ch {ch}: actual={center_diff:?}, expected={exp_u8:?}"
        );
    }

    // 2. 切换为静图 vs 视频（CompareSecondarySource::VideoSurface）跨态渲染，验证视频槽位解析生效。
    let video_b = harness.runtime_mut().state().video_b.expect("video_b");
    {
        let rt = harness.runtime_mut();
        rt.state_mut().binding = Some(CompareDiffBinding::new(
            CompareSecondarySource::VideoSurface(video_b),
            diff_params,
        ));
        rt.invalidate();
    }
    let _ = harness
        .render_frame(1.0 / 60.0)
        .expect("render static vs video compare diff");
    let video_slot = harness
        .runtime_mut()
        .asset_hub()
        .video_surface_slot(video_b)
        .expect("video_b must have committed slot")
        .0;
    assert_eq!(
        harness.runtime_mut().compare_diff_params().len(),
        1,
        "static vs video binding must emit 1 compare_diff_params entry"
    );
    assert_eq!(
        harness.runtime_mut().compare_diff_params()[0].second_texture_slot,
        video_slot
    );

    // 3. 释放副视频句柄后重新渲染：安全降级回主纹理纯红 [220, 40, 40, 255]。
    {
        let rt = harness.runtime_mut();
        rt.asset_hub_mut().release_video_surface(video_b);
        rt.invalidate();
    }
    let img_degraded = harness
        .render_frame(1.0 / 60.0)
        .expect("render degraded primary after secondary release");
    let center_degraded = img_degraded.pixel(64, 64);
    assert!(
        center_degraded[0].abs_diff(220) <= 2
            && center_degraded[1].abs_diff(40) <= 2
            && center_degraded[2].abs_diff(40) <= 2,
        "after releasing secondary handle, output should degrade to primary red [220, 40, 40]: got {center_degraded:?}"
    );
}
