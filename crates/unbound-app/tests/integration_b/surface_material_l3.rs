//! ADR-0085 / Issue #1061 全局表面材质体系 L2 预算不变量与 L3 离屏 GPU 像素验收测试。
//!
//! - L2（无条件运行）：
//!   1. 静止纯卡片页面（仅含 `Card` 无 `Panel`/`Overlay`）在全部 4 档风格下严格 0 常驻模糊 Pass；
//!   2. 多层嵌套 `Panel` + `Overlay` 场景严格遵守 ADR-0069 `MAX_BACKDROP_TIERS = 4` 分层预算不变量。
//! - L3（`#[cfg(feature = "offscreen-test")]`，在真实 Vulkan / Lavapipe 离屏设备运行）：
//!   在单帧内同时渲染高对比度红/青双色底图 + `Card` + `Panel` + `Overlay`，逐像素验证：
//!   1. `Acrylic`：毛玻璃透底混色 + 接缝模糊过渡 + 海拔阴影；
//!   2. `Solid`：全不透明实色零透底 + 保留海拔阴影；
//!   3. `Translucent`：0 模糊 Pass + 半透明透底薄纱；
//!   4. `Flat`：全不透明实色零透底 + 阴影彻底归零（外沿像素与 `Solid` 存在可测量差异）；
//!   5. `system_transparency_enabled = false` 与 `ThemeKind::HighContrast`：无损回退纯色零透底，且不篡改用户保存的 `surface_style`。

use std::collections::BTreeSet;
use unbound_app::prelude::*;
use unbound_gpu::frame::MAX_BACKDROP_TIERS;
use unbound_math::{Rect, Vec2};
use unbound_theme::SurfaceStyle;
use unbound_widgets::settings_card::{SettingsCardDesc, emit_settings_card};
use unbound_widgets::shell::{FeatureCardDesc, emit_feature_card};
use unbound_widgets::{ControlState, FluentIcon, SurfaceChrome, WidgetOutput};

const STATIC_CARD_BASE_KEY: u64 = 6100;
const NESTED_SURFACE_BASE_KEY: u64 = 6200;

/// 仅含多张流内 `Card`（无 `Panel`/`Overlay`）的静止页面。
#[derive(Default)]
struct StaticCardsOnlyApp;

impl Application for StaticCardsOnlyApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        // 混合多种已迁移至 SurfaceChrome::card 的流内卡片原语。
        for i in 0..4u64 {
            let y = 16.0 + (i as f32) * 88.0;
            let card_rect = Rect::new(24.0, y, 280.0, 72.0);
            let sc = emit_settings_card(
                STATIC_CARD_BASE_KEY + i,
                &SettingsCardDesc::new(card_rect, "Card Title"),
                ControlState::default(),
                &[],
                &[],
                &[],
            );
            ui.push(STATIC_CARD_BASE_KEY + i, sc);

            let fc_rect = Rect::new(320.0, y, 260.0, 72.0);
            let fc = emit_feature_card(
                STATIC_CARD_BASE_KEY + 10 + i,
                &FeatureCardDesc::new("Feature", "Summary", FluentIcon::Home).with_rect(fc_rect),
                ControlState::default(),
                &[],
                &[],
            );
            ui.push(STATIC_CARD_BASE_KEY + 10 + i, fc);
        }
    }
}

/// 含 6 层不同 z 深度 `Panel` + `Overlay` 嵌套表面的预算测试应用。
#[derive(Default)]
struct DeepNestedBackdropsApp;

impl Application for DeepNestedBackdropsApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let z_levels = [100u16, 200, 300, 1200, 1400, 1600];
        for (idx, &z) in z_levels.iter().enumerate() {
            let key = NESTED_SURFACE_BASE_KEY + idx as u64;
            let inset = (idx as f32) * 20.0;
            let rect = Rect::new(40.0 + inset, 40.0 + inset, 300.0, 180.0);
            let chrome = if z < unbound_abi::PORTAL_Z_BASE as u16 {
                SurfaceChrome::panel(rect, z).with_node(key)
            } else {
                SurfaceChrome::overlay(rect, z).with_node(key)
            };
            if z >= unbound_abi::PORTAL_Z_BASE as u16 {
                ui.container(
                    key ^ 0x55AA_0000,
                    unbound_abi::RawNodeDesc::container()
                        .absolute()
                        .z_index(unbound_abi::LayerDepth::tier(
                            unbound_abi::LayerTier::GlobalIsland,
                            0,
                        ))
                        .portal_root(),
                    |ov| {
                        ov.push(key, WidgetOutput::default().with_surface(chrome));
                    },
                );
            } else {
                ui.push(key, WidgetOutput::default().with_surface(chrome));
            }
        }
    }
}

#[test]
fn l2_static_card_only_page_emits_zero_blur_passes() {
    let mut rt = AppRuntime::new(StaticCardsOnlyApp, Vec2::new(640.0, 420.0));
    for style in [
        SurfaceStyle::Acrylic,
        SurfaceStyle::Solid,
        SurfaceStyle::Translucent,
        SurfaceStyle::Flat,
    ] {
        rt.context_mut().set_surface_style(style);
        rt.frame(0.016);
        assert!(
            rt.scene().backdrops.is_empty(),
            "static card-only frame must emit 0 persistent blur passes under {style:?}, got {}",
            rt.scene().backdrops.len()
        );
    }
}

#[test]
fn l2_nested_surfaces_respect_max_backdrop_tiers_budget() {
    assert_eq!(
        MAX_BACKDROP_TIERS, 4,
        "ADR-0069 MAX_BACKDROP_TIERS must be 4"
    );

    let mut rt = AppRuntime::new(DeepNestedBackdropsApp, Vec2::new(640.0, 420.0));
    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
    rt.frame(0.016);

    // 6 个不同 z 的 Panel/Overlay 表面仅保留最低 MAX_BACKDROP_TIERS=4 层的 BackdropRequest，
    // 超限高层（z = 1400, 1600）严禁合入 tiers[3]=1200，而是自动降级为不透明 Solid 实底。
    assert_eq!(rt.scene().backdrops.len(), MAX_BACKDROP_TIERS);
    let distinct_z: BTreeSet<u16> = rt
        .scene()
        .backdrops
        .iter()
        .filter(|b| b.z > 0)
        .map(|b| b.z)
        .collect();
    assert_eq!(distinct_z.len(), MAX_BACKDROP_TIERS);
    assert_eq!(
        distinct_z.into_iter().collect::<Vec<u16>>(),
        vec![100, 200, 300, 1200]
    );

    // 校验 GPU 规划统计不会将超限高层合并进第 4 段。
    let gpu_backdrops = unbound_app::collect_backdrops(&rt.scene().backdrops, 1.0);
    let stats = unbound_gpu::plan_frame_backdrop_stats(&gpu_backdrops, 640, 420);
    assert_eq!(stats.tier_count as usize, MAX_BACKDROP_TIERS);
    assert_eq!(stats.composite_count as usize, MAX_BACKDROP_TIERS);

    // 校验超限高层（idx = 4, 5，对应 z = 1400, 1600）在图元流中以不透明 Solid 实底完整绘制，
    // 保留原始尺寸、圆角与描边，且通过运行期 OverlayStackAudit 无幽灵透明底板告警。
    for (idx, expected_z) in [(4usize, 1400u16), (5usize, 1600u16)] {
        let key = NESTED_SURFACE_BASE_KEY + idx as u64;
        let (start, end) = rt.scene().node_spans[&key];
        assert!(end > start, "downgraded surface {key} must emit primitives");
        let base = rt.scene().primitives[start as usize];
        assert_eq!(base.depth_u16(), expected_z);
        assert_eq!(
            base.fill_token_or_uv,
            u32::from(unbound_theme::Token::ACRYLIC_FALLBACK.raw()),
            "overflow surface at z={expected_z} must degrade to ACRYLIC_FALLBACK"
        );
        assert!(
            (base.opacity() - 1.0).abs() < 1e-3,
            "overflow surface at z={expected_z} must be opaque solid, got {}",
            base.opacity()
        );
        let inset = (idx as f32) * 20.0;
        assert_eq!(base.local_pos, [40.0 + inset, 40.0 + inset]);
        assert_eq!(base.size, [300.0, 180.0]);
        assert!(base.border_width > 0);
    }
    assert!(
        unbound_app::testing::audit_overlay_stack(&rt).is_clean(),
        "downgraded overflow overlay surfaces must pass OverlayStackAudit cleanly"
    );

    // 切到 Solid / Translucent / Flat 后，全部 6 个嵌套表面均 0 模糊 Pass。
    for style in [
        SurfaceStyle::Solid,
        SurfaceStyle::Translucent,
        SurfaceStyle::Flat,
    ] {
        rt.context_mut().set_surface_style(style);
        rt.frame(0.016);
        assert!(
            rt.scene().backdrops.is_empty(),
            "nested surfaces must emit 0 backdrop blurs under {style:?}"
        );
    }
}

#[test]
fn l2_five_concurrent_acrylic_overlays_downgrade_top_layer_across_themes() {
    for theme in [
        unbound_theme::ThemeKind::Light,
        unbound_theme::ThemeKind::Dark,
    ] {
        let mut rt = AppRuntime::new(DeepNestedBackdropsApp, Vec2::new(640.0, 420.0));
        rt.set_theme(theme);
        rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
        rt.frame(0.016);

        assert_eq!(
            rt.scene().backdrops.len(),
            MAX_BACKDROP_TIERS,
            "theme={theme:?} must keep exactly MAX_BACKDROP_TIERS backdrops"
        );
        assert!(
            rt.scene().backdrops.iter().all(|b| b.z <= 1200),
            "theme={theme:?} must not emit overflow backdrop requests above tiers[3]"
        );
        // 顶层超限表面（z=1600）在浅色与深色主题下都必须是 1.0 不透明实底。
        let top_key = NESTED_SURFACE_BASE_KEY + 5;
        let (s, _) = rt.scene().node_spans[&top_key];
        let top_base = rt.scene().primitives[s as usize];
        assert_eq!(top_base.depth_u16(), 1600);
        assert!((top_base.opacity() - 1.0).abs() < 1e-3);
        assert_eq!(
            top_base.fill_token_or_uv,
            u32::from(unbound_theme::Token::ACRYLIC_FALLBACK.raw())
        );
        assert!(
            unbound_app::testing::audit_overlay_stack(&rt).is_clean(),
            "theme={theme:?} must pass OverlayStackAudit with zero ghost surfaces"
        );
    }
}

#[cfg(feature = "offscreen-test")]
mod l3_offscreen_pixel_acceptance {
    use super::*;
    use unbound_app::testing::{OffscreenInitError, OffscreenTestHarness};
    use unbound_gpu::data::{BlendMode, CLIP_NONE, GpuPrimitiveInstance, PrimType, SubElement};
    use unbound_theme::{ThemeKind, Token};

    const CARD_RECT: Rect = Rect::new(40.0, 40.0, 200.0, 110.0);
    const PANEL_RECT: Rect = Rect::new(280.0, 40.0, 200.0, 110.0);
    const OVERLAY_RECT: Rect = Rect::new(140.0, 210.0, 240.0, 110.0);

    fn rect_prim(rect: Rect, fill: Token, z: u16) -> GpuPrimitiveInstance {
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            fill_token_or_uv: u32::from(fill.raw()),
            border_token_or_tex: u32::from(Token::NONE.raw()),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                SubElement::Background as u16,
            ),
            extra_payload_idx: 0,
            clip_idx: CLIP_NONE,
            transform_idx: 0,
        }
    }

    /// 单帧内同时渲染高对比度底图（各表面下方左红 DANGER 右绿 SUCCESS 拼色，外沿亮底 ON_SURFACE 供阴影观测）+ Card + Panel + Overlay。
    #[derive(Default)]
    struct SurfaceMaterialL3App;

    impl Application for SurfaceMaterialL3App {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 全部底图与表面通过 ui.push 按严格从后到前顺序提交（z=1 底板 < z=10 条带 < z=200/300/1200 表面）。
            let mut bg_out = WidgetOutput::default();
            bg_out.primitives.push(rect_prim(
                Rect::new(0.0, 0.0, 560.0, 400.0),
                Token::ON_SURFACE,
                1,
            ));
            let stripes = [
                // Card 底层左红右绿（接缝 x=140）
                (Rect::new(40.0, 40.0, 100.0, 110.0), Token::ERROR),
                (Rect::new(140.0, 40.0, 100.0, 110.0), Token::SUCCESS),
                // Panel 底层左红右绿（接缝 x=380）
                (Rect::new(280.0, 40.0, 100.0, 110.0), Token::ERROR),
                (Rect::new(380.0, 40.0, 100.0, 110.0), Token::SUCCESS),
                // Overlay 底层左红右绿（接缝 x=260，外沿保持亮底 ON_SURFACE 供测阴影）
                (Rect::new(140.0, 210.0, 120.0, 110.0), Token::ERROR),
                (Rect::new(260.0, 210.0, 120.0, 110.0), Token::SUCCESS),
            ];
            for (rect, token) in stripes {
                bg_out.primitives.push(rect_prim(rect, token, 10));
            }
            ui.push(1, bg_out);

            // 三个 SurfaceRole 原语均覆盖在对应红/青接缝之上。
            let card_chrome = SurfaceChrome::card(CARD_RECT, 200)
                .with_node(20)
                .with_corner_radii([8.0; 4])
                .with_shadow(0.0);
            ui.push(20, WidgetOutput::default().with_surface(card_chrome));

            let panel_chrome = SurfaceChrome::panel(PANEL_RECT, 300)
                .with_node(21)
                .with_corner_radii([8.0; 4])
                .with_shadow(0.0);
            ui.push(21, WidgetOutput::default().with_surface(panel_chrome));

            let overlay_chrome = SurfaceChrome::overlay(OVERLAY_RECT, 1200)
                .with_node(22)
                .with_corner_radii([8.0; 4])
                .with_shadow(18.0);
            ui.push(22, WidgetOutput::default().with_surface(overlay_chrome));
        }
    }

    fn sample_rgba(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * width + x) * 4) as usize;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    }

    fn sample_rgb(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
        let px = sample_rgba(rgba, width, x, y);
        [px[0], px[1], px[2]]
    }

    fn chroma(rgb: [u8; 3]) -> u8 {
        let max_c = rgb[0].max(rgb[1]).max(rgb[2]);
        let min_c = rgb[0].min(rgb[1]).min(rgb[2]);
        max_c - min_c
    }

    fn channel_diff(a: [u8; 3], b: [u8; 3]) -> i32 {
        (i32::from(a[0]) - i32::from(b[0])).abs()
            + (i32::from(a[1]) - i32::from(b[1])).abs()
            + (i32::from(a[2]) - i32::from(b[2])).abs()
    }

    fn luma(rgb: [u8; 3]) -> i32 {
        (i32::from(rgb[0]) * 30 + i32::from(rgb[1]) * 59 + i32::from(rgb[2]) * 11) / 100
    }

    #[test]
    fn l3_offscreen_four_surface_styles_and_degradation_pixel_acceptance() {
        let mut harness = match OffscreenTestHarness::try_new(SurfaceMaterialL3App, 560, 400) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 surface material pixel acceptance test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let render_mode = |h: &mut OffscreenTestHarness<SurfaceMaterialL3App>,
                           theme: ThemeKind,
                           style: SurfaceStyle,
                           sys_transparency: bool| {
            h.runtime_mut().set_theme(theme);
            h.runtime_mut().context_mut().set_surface_style(style);
            h.runtime_mut()
                .context_mut()
                .set_transparency_enabled(sys_transparency);
            h.runtime_mut().invalidate();
            h.render_frame(1.0 / 60.0)
                .expect("render surface material L3 frame")
        };

        // 1. Acrylic（Dark + 系统透明开启）：Panel/Overlay 产出毛玻璃模糊 + 透底混色；Card 半透明透底但 0 模糊。
        let acrylic = render_mode(&mut harness, ThemeKind::Dark, SurfaceStyle::Acrylic, true);
        assert_eq!(
            harness.runtime().scene().backdrops.len(),
            2,
            "Acrylic frame with 1 Card + 1 Panel + 1 Overlay must emit exactly 2 backdrop blurs (Panel + Overlay, 0 for Card)"
        );
        let acrylic_card_l = sample_rgb(&acrylic.rgba, acrylic.width, 80, 95);
        let acrylic_card_r = sample_rgb(&acrylic.rgba, acrylic.width, 200, 95);
        let acrylic_ov_l = sample_rgb(&acrylic.rgba, acrylic.width, 180, 265);
        let acrylic_ov_r = sample_rgb(&acrylic.rgba, acrylic.width, 340, 265);
        assert!(
            acrylic_card_l[0] > acrylic_card_r[0] && acrylic_card_r[1] > acrylic_card_l[1],
            "Acrylic Card must transmit underlying crimson/cyan tint: left={acrylic_card_l:?}, right={acrylic_card_r:?}"
        );
        assert!(
            acrylic_ov_l[0] > acrylic_ov_r[0] && acrylic_ov_r[1] > acrylic_ov_l[1],
            "Acrylic Overlay must transmit blurred crimson/cyan backdrop: left={acrylic_ov_l:?}, right={acrylic_ov_r:?}"
        );
        // ADR-0127 / #2281 / #2317：高饱和红/青实底（bg_cov = 1.0）暗色 Overlay 量化防透脏色度上限门禁（<= 64，< 25% 满量程）
        // 与接缝处模糊平滑过渡验证：定义域锚定于 Token::ERROR / Token::SUCCESS 实底夹具（非理论满饱和纯红极值），
        // OPT-4（fill_opacity = 0.04）下保留健康克制的环境透色与更高动态范围，同时严格拦截未收敛透脏回归。
        let acrylic_ov_seam = sample_rgb(&acrylic.rgba, acrylic.width, 260, 265);
        let acrylic_ov_seam_l = sample_rgb(&acrylic.rgba, acrylic.width, 256, 265);
        let acrylic_ov_seam_r = sample_rgb(&acrylic.rgba, acrylic.width, 264, 265);
        let chroma_l = chroma(acrylic_ov_l);
        let chroma_r = chroma(acrylic_ov_r);
        let chroma_seam = chroma(acrylic_ov_seam);
        let acrylic_seam_step = channel_diff(acrylic_ov_seam_l, acrylic_ov_seam_r);
        let acrylic_far_step = channel_diff(acrylic_ov_l, acrylic_ov_r);
        assert!(
            chroma_l <= 64 && chroma_r <= 64 && chroma_seam <= 64,
            "Dark Acrylic Overlay over opaque high-saturation red/cyan backdrop must keep chroma <= 64 (ADR-0127 anti-muddy floor): left={acrylic_ov_l:?} ({chroma_l}), right={acrylic_ov_r:?} ({chroma_r}), seam={acrylic_ov_seam:?} ({chroma_seam})"
        );
        assert!(
            acrylic_ov_l[0] >= acrylic_ov_seam[0]
                && acrylic_ov_seam[0] >= acrylic_ov_r[0]
                && acrylic_ov_r[1] >= acrylic_ov_seam[1]
                && acrylic_ov_seam[1] >= acrylic_ov_l[1]
                && acrylic_seam_step < acrylic_far_step,
            "Dark Acrylic Overlay must produce smooth blurred transition across red/cyan seam: left={acrylic_ov_l:?}, seam_l={acrylic_ov_seam_l:?}, seam={acrylic_ov_seam:?}, seam_r={acrylic_ov_seam_r:?}, right={acrylic_ov_r:?}"
        );

        // 2. Solid：全不透明实底，红/青底色完全不透出，且保留 Overlay 外沿海拔阴影。
        let solid = render_mode(&mut harness, ThemeKind::Dark, SurfaceStyle::Solid, true);
        assert!(harness.runtime().scene().backdrops.is_empty());
        let solid_card_l = sample_rgb(&solid.rgba, solid.width, 80, 95);
        let solid_card_r = sample_rgb(&solid.rgba, solid.width, 200, 95);
        let solid_ov_l = sample_rgb(&solid.rgba, solid.width, 180, 265);
        let solid_ov_r = sample_rgb(&solid.rgba, solid.width, 340, 265);
        assert!(
            channel_diff(solid_card_l, solid_card_r) <= 2,
            "Solid Card must be opaque with zero color bleed: left={solid_card_l:?}, right={solid_card_r:?}"
        );
        assert!(
            channel_diff(solid_ov_l, solid_ov_r) <= 2,
            "Solid Overlay must be opaque with zero color bleed: left={solid_ov_l:?}, right={solid_ov_r:?}"
        );
        // 采样 Overlay 正下方外沿 4px 处的浅灰背景（y = 324），验证阴影使像素比纯浅灰底（y = 385）更暗。
        let solid_shadow_px = sample_rgb(&solid.rgba, solid.width, 260, 324);
        let bg_ref_px = sample_rgb(&solid.rgba, solid.width, 260, 385);
        assert!(
            luma(solid_shadow_px) < luma(bg_ref_px) - 3,
            "Solid Overlay must cast visible elevation shadow: shadow={solid_shadow_px:?}, bg={bg_ref_px:?}"
        );

        // 3. Translucent：0 模糊 Pass，但红/青底色仍通过半透明薄纱清晰透出。
        let translucent = render_mode(
            &mut harness,
            ThemeKind::Dark,
            SurfaceStyle::Translucent,
            true,
        );
        assert!(harness.runtime().scene().backdrops.is_empty());
        let trans_ov_l = sample_rgb(&translucent.rgba, translucent.width, 180, 265);
        let trans_ov_r = sample_rgb(&translucent.rgba, translucent.width, 340, 265);
        assert!(
            trans_ov_l[0] > trans_ov_r[0] && trans_ov_r[1] > trans_ov_l[1],
            "Translucent Overlay must transmit underlying color without blur: left={trans_ov_l:?}, right={trans_ov_r:?}"
        );
        assert!(
            channel_diff(trans_ov_l, solid_ov_l) > 8,
            "Translucent pixels must differ measurably from Solid: trans={trans_ov_l:?}, solid={solid_ov_l:?}"
        );
        let trans_ov_seam_l = sample_rgb(&translucent.rgba, translucent.width, 256, 265);
        let trans_ov_seam_r = sample_rgb(&translucent.rgba, translucent.width, 264, 265);
        let trans_seam_step = channel_diff(trans_ov_seam_l, trans_ov_seam_r);
        assert!(
            acrylic_seam_step < trans_seam_step,
            "Acrylic Overlay blur across red/cyan seam must be strictly smoother than unblurred Translucent: acrylic_seam_step={acrylic_seam_step}, trans_seam_step={trans_seam_step}"
        );

        // 4. Flat：0 模糊 Pass，全不透明实色，且 Overlay 外沿零阴影（与浅灰底色一致，显著亮于 Solid 阴影像素）。
        let flat = render_mode(&mut harness, ThemeKind::Dark, SurfaceStyle::Flat, true);
        assert!(harness.runtime().scene().backdrops.is_empty());
        let flat_ov_l = sample_rgb(&flat.rgba, flat.width, 180, 265);
        let flat_ov_r = sample_rgb(&flat.rgba, flat.width, 340, 265);
        assert!(
            channel_diff(flat_ov_l, flat_ov_r) <= 2,
            "Flat Overlay must be opaque: left={flat_ov_l:?}, right={flat_ov_r:?}"
        );
        let flat_outer_px = sample_rgb(&flat.rgba, flat.width, 260, 324);
        let flat_bg_ref = sample_rgb(&flat.rgba, flat.width, 260, 385);
        assert!(
            channel_diff(flat_outer_px, flat_bg_ref) <= 2,
            "Flat Overlay must emit zero drop shadow outside bounds: outer={flat_outer_px:?}, bg={flat_bg_ref:?}"
        );
        assert!(
            luma(flat_outer_px) > luma(solid_shadow_px) + 3,
            "Flat outer edge must be measurably brighter than Solid shadow: flat={flat_outer_px:?}, solid={solid_shadow_px:?}"
        );

        // 5. OS 系统透明关闭降级：Acrylic 无损回退为纯色实底，且不篡改用户保存的 surface_style。
        let degraded_sys = render_mode(&mut harness, ThemeKind::Dark, SurfaceStyle::Acrylic, false);
        assert_eq!(
            harness.runtime().context().surface_style(),
            SurfaceStyle::Acrylic
        );
        assert!(harness.runtime().scene().backdrops.is_empty());
        let deg_ov_l = sample_rgb(&degraded_sys.rgba, degraded_sys.width, 180, 265);
        let deg_ov_r = sample_rgb(&degraded_sys.rgba, degraded_sys.width, 340, 265);
        assert!(
            channel_diff(deg_ov_l, deg_ov_r) <= 2,
            "System transparency disabled must degrade Acrylic to opaque solid: left={deg_ov_l:?}, right={deg_ov_r:?}"
        );

        // 6. HighContrast 高对比度主题降级：Acrylic 无损回退为高对比度纯色实底，且不篡改 surface_style。
        let degraded_hc = render_mode(
            &mut harness,
            ThemeKind::HighContrast,
            SurfaceStyle::Acrylic,
            true,
        );
        assert_eq!(
            harness.runtime().context().surface_style(),
            SurfaceStyle::Acrylic
        );
        assert!(harness.runtime().scene().backdrops.is_empty());
        let hc_ov_l = sample_rgb(&degraded_hc.rgba, degraded_hc.width, 180, 265);
        let hc_ov_r = sample_rgb(&degraded_hc.rgba, degraded_hc.width, 340, 265);
        assert!(
            channel_diff(hc_ov_l, hc_ov_r) <= 2,
            "HighContrast must degrade Acrylic to opaque solid: left={hc_ov_l:?}, right={hc_ov_r:?}"
        );
    }

    #[derive(Default)]
    struct LightOverlayBackdropApp;

    impl Application for LightOverlayBackdropApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let mut bg_out = WidgetOutput::default();
            bg_out.primitives.push(rect_prim(
                Rect::new(0.0, 0.0, 320.0, 200.0),
                Token::SURFACE,
                1,
            ));
            ui.push(1, bg_out);

            let overlay_chrome = SurfaceChrome::overlay(Rect::new(60.0, 40.0, 200.0, 120.0), 1200)
                .with_node(20)
                .with_corner_radii([8.0; 4])
                .with_shadow(0.0);
            ui.push(20, WidgetOutput::default().with_surface(overlay_chrome));
        }
    }

    #[test]
    fn l3_offscreen_light_theme_acrylic_overlay_renders_bright_tint_not_dark_charcoal() {
        let mut harness = match OffscreenTestHarness::try_new(LightOverlayBackdropApp, 320, 200) {
            Ok(h) => h,
            Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                eprintln!("skipping L3 light overlay backdrop test: {reason}");
                return;
            }
            Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
        };

        let render_overlay = |h: &mut OffscreenTestHarness<LightOverlayBackdropApp>,
                              theme: ThemeKind| {
            h.runtime_mut().set_theme(theme);
            h.runtime_mut()
                .context_mut()
                .set_surface_style(SurfaceStyle::Acrylic);
            h.runtime_mut().context_mut().set_transparency_enabled(true);
            h.runtime_mut().invalidate();
            h.render_frame(1.0 / 60.0)
                .expect("render light/dark acrylic overlay frame")
        };

        let light_frame = render_overlay(&mut harness, ThemeKind::Light);
        assert_eq!(
            harness.runtime().scene().backdrops.len(),
            1,
            "Light Acrylic overlay must emit 1 backdrop request"
        );
        let light_px = sample_rgb(&light_frame.rgba, light_frame.width, 160, 100);
        assert!(
            light_px[0] >= 180 && light_px[1] >= 180 && light_px[2] >= 180,
            "Light Acrylic overlay center must render bright light-tinted pixels (>= 180), got {light_px:?}"
        );

        let dark_frame = render_overlay(&mut harness, ThemeKind::Dark);
        let dark_px = sample_rgb(&dark_frame.rgba, dark_frame.width, 160, 100);
        assert!(
            dark_px[0] < 120 && dark_px[1] < 120 && dark_px[2] < 120,
            "Dark Acrylic overlay center must remain dark charcoal (< 120), got {dark_px:?}"
        );
        assert!(
            channel_diff(light_px, dark_px) > 150,
            "Light and Dark Acrylic overlays must differ clearly: light={light_px:?}, dark={dark_px:?}"
        );
    }

    /// 暗色透明云母窗口（`clear_alpha = 0.0`）双区域对照场景：
    /// - 左侧：暗色设置页卡片底板（`Token::CARD_BG`）+ 完整 `SurfaceChrome::overlay` 双层合成；
    /// - 右侧：纯透明窗口清屏（仅 `clear_alpha = 0.0`，无底板图元）+ 完整 `SurfaceChrome::overlay` 双层合成。
    #[derive(Default)]
    struct DarkTransparentMicaOverlayApp;

    impl Application for DarkTransparentMicaOverlayApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 左侧暗色设置页卡片底板（仅覆盖左半区，右侧留出纯透明窗口清屏区）。
            let mut card_bg_out = WidgetOutput::default();
            card_bg_out.primitives.push(rect_prim(
                Rect::new(20.0, 30.0, 220.0, 200.0),
                Token::CARD_BG,
                10,
            ));
            ui.push(1, card_bg_out);

            // 左侧完整双层 Overlay（Pass 2 后景合成 + UI Pass 前景 base 矩形二次叠加），覆盖在 CARD_BG 上方。
            let card_overlay = SurfaceChrome::overlay(Rect::new(40.0, 50.0, 180.0, 160.0), 1200)
                .with_node(20)
                .with_corner_radii([8.0; 4])
                .with_shadow(0.0);
            ui.push(20, WidgetOutput::default().with_surface(card_overlay));

            // 右侧完整双层 Overlay，覆盖在纯 clear_alpha = 0.0 透明窗口空白处（距卡片 > 60px，远超 20px 模糊半径）。
            let clear_overlay = SurfaceChrome::overlay(Rect::new(300.0, 50.0, 180.0, 160.0), 1200)
                .with_node(21)
                .with_corner_radii([8.0; 4])
                .with_shadow(0.0);
            ui.push(21, WidgetOutput::default().with_surface(clear_overlay));
        }
    }

    #[test]
    fn l3_offscreen_dark_transparent_mica_overlay_dual_layer_alpha_acceptance() {
        let mut harness =
            match OffscreenTestHarness::try_new(DarkTransparentMicaOverlayApp, 520, 260) {
                Ok(h) => h.with_on_before_render(|rt| {
                    rt.set_theme(ThemeKind::Dark);
                    rt.set_backdrop(Some(WindowBackdropMaterial::Tabbed));
                    rt.set_clear_alpha(0.0);
                    rt.context_mut().backdrop_active = true;
                    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
                    rt.context_mut().set_transparency_enabled(true);
                }),
                Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                    eprintln!("skipping L3 dark transparent mica overlay test: {reason}");
                    return;
                }
                Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
            };

        let frame = harness
            .render_frame(1.0 / 60.0)
            .expect("render dark transparent mica overlay frame");

        assert_eq!(
            harness.runtime().scene().backdrops.len(),
            2,
            "Dark transparent mica frame with 2 Overlay surfaces must emit 2 Pass 2 backdrop requests"
        );

        // 验证窗口透明清屏生效（空白处 alpha == 0）且 CARD_BG 为低不透明度半透明卡片。
        let clear_bg_px = sample_rgba(&frame.rgba, frame.width, 500, 12);
        assert_eq!(
            clear_bg_px[3], 0,
            "Transparent window clear region must have alpha == 0, got {clear_bg_px:?}"
        );
        let card_only_px = sample_rgba(&frame.rgba, frame.width, 28, 38);
        assert!(
            card_only_px[3] > 0 && card_only_px[3] < 60,
            "Dark settings CARD_BG outside overlay must remain translucent low-alpha card, got {card_only_px:?}"
        );

        // 采样两个弹层中心像素：均经历 Pass 2 后景合成 + UI Pass 前景 base 矩形二次叠加。
        let card_ov_px = sample_rgba(&frame.rgba, frame.width, 130, 130);
        let clear_ov_px = sample_rgba(&frame.rgba, frame.width, 390, 130);
        eprintln!(
            "[L3 OPT-4 dual-layer] card_only={card_only_px:?}, clear_bg={clear_bg_px:?}, card_ov={card_ov_px:?}, clear_ov={clear_ov_px:?}"
        );

        // OPT-4（#2316 / #2317）：硬断言最终 Alpha 落在 108..=132（预期清屏间隙约 114、卡片约 121），
        // 显式防止回归至 >= 138 的偏厚近实底状态。
        assert!(
            (108..=132).contains(&card_ov_px[3]),
            "Dark Acrylic Overlay over transparent CARD_BG must land in alpha 108..=132 (OPT-4), got {card_ov_px:?}"
        );
        assert!(
            (108..=132).contains(&clear_ov_px[3]),
            "Dark Acrylic Overlay over pure transparent clear_alpha=0.0 must land in alpha 108..=132 (OPT-4), got {clear_ov_px:?}"
        );
    }

    fn rgba_rect_prim(rect: Rect, rgba: [u8; 4], z: u16) -> GpuPrimitiveInstance {
        let flags = unbound_gpu::PrimFlags::with_sub(
            SubElement::Background,
            unbound_gpu::PrimFlags::DIRECT_RGBA_FILL,
        )
        .bits();
        GpuPrimitiveInstance {
            chunk_id: [0, 0],
            local_pos: [rect.origin.x, rect.origin.y],
            size: [rect.size.x, rect.size.y],
            corner_radii: [0; 4],
            border_width: 0,
            shadow_blur: 0,
            z_and_opacity: GpuPrimitiveInstance::pack_z_opacity(z, 1.0),
            fill_token_or_uv: unbound_gpu::pack_rgba8(rgba),
            border_token_or_tex: u32::from(Token::NONE.raw()),
            prim_type_and_flags: GpuPrimitiveInstance::pack_type(
                PrimType::RoundedRect,
                BlendMode::Normal,
                flags,
            ),
            extra_payload_idx: 0,
            clip_idx: CLIP_NONE,
            transform_idx: 0,
        }
    }

    fn region_luma_stats(
        rgba: &[u8],
        width: u32,
        x0: u32,
        y0: u32,
        x1: u32,
        y1: u32,
    ) -> (f32, f32) {
        let mut vals = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let rgb = sample_rgb(rgba, width, x, y);
                let l = 0.299 * f32::from(rgb[0])
                    + 0.587 * f32::from(rgb[1])
                    + 0.114 * f32::from(rgb[2]);
                vals.push(l);
            }
        }
        let n = vals.len() as f32;
        let mean = vals.iter().sum::<f32>() / n;
        let var = vals.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n;
        (mean, var.sqrt())
    }

    /// 暗色云母底色 `rgb(26, 33, 44)` 与其上暗色卡片 `rgb(38, 45, 56)` 交界处的瞬态浮层：
    /// 直接通过真实 GPU Pass 2 + 前景底板二次叠加验证 OPT-4 下跨边界亮度梯度 `ΔRGB`、噪点标准差与信噪比（SNR）。
    #[derive(Default)]
    struct DarkTransparentMicaStraddleApp;

    impl Application for DarkTransparentMicaStraddleApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            // 左侧：暗色卡片叠于云母后的实拍参考色 rgb(38, 45, 56)（x = 0..220）。
            // 右侧：暗色桌面云母参考色 rgb(26, 33, 44)（x = 220..440）。
            let mut bg_out = WidgetOutput::default();
            bg_out.primitives.push(rgba_rect_prim(
                Rect::new(0.0, 0.0, 220.0, 260.0),
                [38, 45, 56, 255],
                10,
            ));
            bg_out.primitives.push(rgba_rect_prim(
                Rect::new(220.0, 0.0, 220.0, 260.0),
                [26, 33, 44, 255],
                10,
            ));
            ui.push(1, bg_out);

            // 单个瞬态 Overlay 横跨 x = 220 边界（左半区覆盖暗色卡片，右半区覆盖暗色云母）。
            let straddle_overlay =
                SurfaceChrome::overlay(Rect::new(100.0, 50.0, 240.0, 160.0), 1200)
                    .with_node(20)
                    .with_corner_radii([8.0; 4])
                    .with_shadow(0.0);
            ui.push(20, WidgetOutput::default().with_surface(straddle_overlay));
        }
    }

    #[test]
    fn l3_offscreen_dark_transparent_mica_overlay_gradient_and_snr_acceptance() {
        let mut harness =
            match OffscreenTestHarness::try_new(DarkTransparentMicaStraddleApp, 440, 260) {
                Ok(h) => h.with_on_before_render(|rt| {
                    rt.set_theme(ThemeKind::Dark);
                    rt.set_backdrop(Some(WindowBackdropMaterial::Tabbed));
                    rt.context_mut().backdrop_active = true;
                    rt.context_mut().set_surface_style(SurfaceStyle::Acrylic);
                    rt.context_mut().set_transparency_enabled(true);
                }),
                Err(OffscreenInitError::NoVulkanDevice(reason)) => {
                    eprintln!("skipping L3 dark transparent mica gradient/SNR test: {reason}");
                    return;
                }
                Err(err) => panic!("OffscreenTestHarness init failed: {err}"),
            };

        let frame = harness
            .render_frame(1.0 / 60.0)
            .expect("render dark transparent mica straddle frame");

        let (card_mean, card_std) = region_luma_stats(&frame.rgba, frame.width, 120, 90, 180, 170);
        let (mica_mean, mica_std) = region_luma_stats(&frame.rgba, frame.width, 260, 90, 320, 170);
        let delta_luma = (card_mean - mica_mean).abs();
        let noise_std = mica_std.max(card_std).max(1e-3);
        let snr = delta_luma / noise_std;
        eprintln!(
            "[L3 OPT-4 straddle] card_mean={card_mean:.2}(std={card_std:.2}), mica_mean={mica_mean:.2}(std={mica_std:.2}), delta_luma={delta_luma:.2}, snr={snr:.2}"
        );

        assert!(
            card_mean > mica_mean && delta_luma >= 2.0,
            "OPT-4 dark acrylic overlay straddling card/mica boundary must show visible luminance gradient (>= 2.0), got delta_luma={delta_luma:.2} (card={card_mean:.2}, mica={mica_mean:.2})"
        );
        assert!(
            noise_std <= 1.25,
            "OPT-4 dark acrylic overlay noise std must stay <= 1.25 (noise_opacity=0.008), got {noise_std:.2}"
        );
        assert!(
            snr >= 1.5,
            "OPT-4 dark acrylic overlay boundary gradient must clearly exceed noise floor (SNR >= 1.5), got snr={snr:.2} (delta_luma={delta_luma:.2}, noise_std={noise_std:.2})"
        );
    }
}
