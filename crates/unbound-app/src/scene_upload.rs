//! 场景上传：把逻辑像素的场景收集器转换为 GPU 上传描述。
//!
//! 窗口路径与离屏路径**必须**走同一份转换。若两边各写一份，产出的画面
//! 就会有系统性差异——离屏断言会拿窗口里永远不会出现的像素去对账。
//! 因此这段转换属于框架，而不是某个外壳的私有逻辑。

use unbound_gpu::data::PassLayer;
use unbound_gpu::frame::BackdropRequest;
use unbound_gpu::{Camera, Renderer, SceneUpload};
use unbound_theme::{AcrylicPreset, AcrylicRecipe, Palette, ThemeKind, Token};
use unbound_widgets::BackdropRequest as WidgetBackdrop;

/// 按当前主题与透明效果开关收集需要应用内亚克力的浮层请求，并换算为物理像素（ADR-0067）。
///
/// 控件侧的矩形是逻辑像素；GPU 侧的背板矩形是物理像素，两者相差一个 `effective_scale`。
/// 当处于高对比度主题、透明效果关闭或预设为 [`AcrylicPreset::Solid`] 且未显式覆写物理参数时，
/// 该请求会被跳过，交由前景纯色回退底板承接。
#[must_use]
pub fn collect_backdrops_for_theme(
    backdrops: &[WidgetBackdrop],
    effective_scale: f32,
    theme: ThemeKind,
    palette: &Palette,
    transparency_enabled: bool,
) -> Vec<BackdropRequest> {
    let tint_token = palette.color(Token::ACRYLIC_TINT_TRANSIENT);
    let mut collected = backdrops
        .iter()
        .filter_map(|b| {
            let has_override = b.tint_color.is_some()
                || b.luminosity_opacity.is_some()
                || b.noise_opacity.is_some()
                || b.saturation.is_some();
            let recipe = AcrylicRecipe::resolve(theme, b.preset, tint_token, transparency_enabled);
            if recipe.is_none() && !has_override {
                // 高对比度、关闭透明效果或 Solid 预设跳过 GPU 模糊 Pass。
                if !transparency_enabled
                    || matches!(theme, ThemeKind::HighContrast)
                    || matches!(b.preset, AcrylicPreset::Solid)
                {
                    return None;
                }
            }
            let (tint_color, luminosity_opacity, noise_opacity, saturation) = match recipe {
                Some(r) => (
                    b.tint_color.unwrap_or(r.tint_color),
                    b.luminosity_opacity.unwrap_or(r.luminosity_opacity),
                    b.noise_opacity.unwrap_or(r.noise_opacity),
                    b.saturation.unwrap_or(r.saturation),
                ),
                None => (
                    b.tint_color.unwrap_or([0.0; 4]),
                    b.luminosity_opacity.unwrap_or(0.0),
                    b.noise_opacity.unwrap_or(0.0),
                    b.saturation.unwrap_or(0.0),
                ),
            };
            Some(BackdropRequest {
                rect: [
                    b.rect.origin.x * effective_scale,
                    b.rect.origin.y * effective_scale,
                    b.rect.size.x * effective_scale,
                    b.rect.size.y * effective_scale,
                ],
                radius: b.blur * effective_scale,
                corner_radii: [
                    b.corner_radii[0] * effective_scale,
                    b.corner_radii[1] * effective_scale,
                    b.corner_radii[2] * effective_scale,
                    b.corner_radii[3] * effective_scale,
                ],
                layer_key_prefix: (PassLayer::Overlay as u64) << 56,
                split_z: b.z,
                tint_color,
                luminosity_opacity,
                noise_opacity,
                saturation,
                corner_n: b.corner_n,
                fade_opacity: if b.opacity.is_finite() {
                    b.opacity.clamp(0.0, 1.0)
                } else {
                    1.0
                },
            })
        })
        .collect::<Vec<_>>();
    // 单源预算仲裁（ADR-0147 / #2361）：`MAX_BACKDROP_TIERS = 4` 仅在 `LayerAllocator` 执行降级仲裁；
    // 上传阶段不再静默截断丢弃高层请求，仅以 `debug_assert!` 与告警暴露上游超限。
    let mut distinct_pos_z: Vec<u16> = collected
        .iter()
        .map(|req| req.split_z)
        .filter(|&z| z > 0)
        .collect();
    distinct_pos_z.sort_unstable();
    distinct_pos_z.dedup();
    if distinct_pos_z.len() > unbound_gpu::MAX_BACKDROP_TIERS {
        tracing::warn!(
            tiers = distinct_pos_z.len(),
            max_tiers = unbound_gpu::MAX_BACKDROP_TIERS,
            ?distinct_pos_z,
            "collect_backdrops_for_theme received distinct split_z tiers exceeding MAX_BACKDROP_TIERS"
        );
    }
    debug_assert!(
        distinct_pos_z.len() <= unbound_gpu::MAX_BACKDROP_TIERS,
        "upstream must arbitrate backdrop tiers to <= MAX_BACKDROP_TIERS ({}), got {} ({distinct_pos_z:?})",
        unbound_gpu::MAX_BACKDROP_TIERS,
        distinct_pos_z.len()
    );
    collected
}

/// 收集需要模糊背景的浮层请求，并换算为物理像素（默认使用 Win11 深色主题与开启透明效果）。
#[must_use]
pub fn collect_backdrops(
    backdrops: &[WidgetBackdrop],
    effective_scale: f32,
) -> Vec<BackdropRequest> {
    collect_backdrops_for_theme(
        backdrops,
        effective_scale,
        ThemeKind::Dark,
        &unbound_theme::win11::dark(),
        true,
    )
}

/// 将场景收集器中的本帧 64B 扩展 HDR 检视参数同步至 GPU 渲染器。
///
/// 无扩展检视参数时显式清空渲染器槽位，确保前一帧的检视参数不会跨帧残留。
pub fn sync_scene_inspector_params(
    renderer: &mut Renderer,
    scene: &unbound_widgets::SceneCollector,
) {
    if scene.inspector_params.is_empty() {
        renderer.clear_inspector_params();
    } else {
        renderer.write_inspector_params(&scene.inspector_params);
    }
}

/// 将本帧 64B GPU 双纹理对比差值参数表同步至 GPU 渲染器（ADR-0144）。
///
/// 无对比参数时显式清空渲染器槽位，确保前一帧的对比参数不会跨帧残留。
pub fn sync_scene_compare_diff_params(
    renderer: &mut Renderer,
    params: &[unbound_gpu::GpuCompareDiffParams],
) {
    if params.is_empty() {
        renderer.clear_compare_diff_params();
    } else {
        renderer.write_compare_diff_params(params);
    }
}

/// 由场景收集器构造 GPU 上传描述。
///
/// `backdrops` 由调用方持有：[`SceneUpload`] 借用它，因此它不能是本函数
/// 内部的临时值——否则返回值会指向已经销毁的内存。
#[must_use]
pub fn scene_upload<'a>(
    scene: &'a unbound_widgets::SceneCollector,
    backdrops: &'a [BackdropRequest],
    camera: Camera,
    generation: u64,
    dirty_ranges: &'a [(u32, u32)],
    aux_changed: bool,
) -> SceneUpload<'a> {
    scene_upload_with_canvas_camera(
        scene,
        backdrops,
        camera,
        None,
        generation,
        dirty_ranges,
        aux_changed,
    )
}

/// 由场景收集器与可选画布相机构造双相机分层 GPU 上传描述。
///
/// 当 `scene.canvas_primitive_count > 0` 时，`primitives[0..canvas_primitive_count]`
/// 将通过 `PassLayer::Canvas` 通道使用 `canvas_camera`（若为 `None` 则回退至 `camera`）渲染，
/// 其余图元与 `OverlaySurface` 继续通过 `PassLayer::Ui` 使用 `camera` 渲染。
#[must_use]
pub fn scene_upload_with_canvas_camera<'a>(
    scene: &'a unbound_widgets::SceneCollector,
    backdrops: &'a [BackdropRequest],
    camera: Camera,
    canvas_camera: Option<Camera>,
    generation: u64,
    dirty_ranges: &'a [(u32, u32)],
    aux_changed: bool,
) -> SceneUpload<'a> {
    SceneUpload {
        primitives: &scene.primitives,
        transforms: &scene.transforms,
        clips: &scene.clips,
        payloads: &scene.payloads,
        generation,
        camera,
        key_prefix: (PassLayer::Ui as u64) << 56,
        dirty_ranges,
        aux_changed,
        backdrops,
        canvas_camera,
        canvas_primitive_count: scene.canvas_primitive_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_math::Rect;

    #[test]
    fn collect_backdrops_scales_blur_and_corner_radii_independently() {
        let mut widget_req =
            unbound_widgets::SurfaceChrome::overlay(Rect::new(10.0, 20.0, 200.0, 120.0), 1100)
                .with_node(7)
                .with_radius(8.0)
                .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .expect("backdrop request");
        widget_req.blur = 24.0;
        let gpu_reqs = collect_backdrops(&[widget_req], 1.5);
        assert_eq!(gpu_reqs.len(), 1);
        let req = gpu_reqs[0];
        assert_eq!(req.rect, [15.0, 30.0, 300.0, 180.0]);
        assert_eq!(req.radius, 36.0);
        assert_eq!(req.corner_radii, [12.0, 12.0, 12.0, 12.0]);
        assert_eq!(req.split_z, 1100);
        // 对齐 #2320 (OPT-4) 暗色瞬态亚克力 luminosity_opacity = 0.58。
        assert!((req.luminosity_opacity - 0.58).abs() < 1e-6);
        assert!(req.noise_opacity > 0.0);
    }

    #[test]
    fn collect_backdrops_for_theme_skips_in_high_contrast_or_transparency_off() {
        let widget_req =
            unbound_widgets::SurfaceChrome::overlay(Rect::new(0.0, 0.0, 160.0, 90.0), 0)
                .with_node(9)
                .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .expect("transient acrylic request");
        let dark = unbound_theme::win11::dark();
        assert!(
            collect_backdrops_for_theme(&[widget_req], 1.0, ThemeKind::HighContrast, &dark, true)
                .is_empty()
        );
        assert!(
            collect_backdrops_for_theme(&[widget_req], 1.0, ThemeKind::Dark, &dark, false)
                .is_empty()
        );
        let light = unbound_theme::win11::light();
        let resolved =
            collect_backdrops_for_theme(&[widget_req], 1.0, ThemeKind::Light, &light, true);
        assert_eq!(resolved.len(), 1);
        assert!(resolved[0].tint_color[0] > 0.9);
    }
    #[test]
    fn collect_backdrops_forwards_fade_opacity() {
        let default_req =
            unbound_widgets::SurfaceChrome::overlay(Rect::new(0.0, 0.0, 120.0, 48.0), 0)
                .with_node(11)
                .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .expect("default backdrop request");
        let fading_req =
            unbound_widgets::SurfaceChrome::overlay(Rect::new(0.0, 60.0, 120.0, 48.0), 0)
                .with_node(12)
                .with_opacity(0.35)
                .resolve(unbound_widgets::SurfaceContext::default().with_supports_backdrop(true))
                .backdrop
                .expect("fading backdrop request");
        let gpu_reqs = collect_backdrops(&[default_req, fading_req], 1.0);
        assert_eq!(gpu_reqs.len(), 2);
        assert!((gpu_reqs[0].fade_opacity - 1.0).abs() < 1e-6);
        assert!((gpu_reqs[1].fade_opacity - 0.35).abs() < 1e-6);
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "MAX_BACKDROP_TIERS")]
    fn collect_backdrops_asserts_distinct_positive_split_z_within_max_tiers() {
        let ctx = unbound_widgets::SurfaceContext::default().with_supports_backdrop(true);
        let z_list = [100u16, 200, 300, 1200, 1200, 1400, 1600, 0];
        let widget_reqs: Vec<WidgetBackdrop> = z_list
            .into_iter()
            .enumerate()
            .map(|(i, z)| {
                unbound_widgets::SurfaceChrome::overlay(
                    Rect::new(i as f32 * 20.0, 10.0, 120.0, 80.0),
                    z,
                )
                .with_node(20 + i as u64)
                .resolve(ctx)
                .backdrop
                .expect("acrylic backdrop request")
            })
            .collect();
        // 超出 MAX_BACKDROP_TIERS 的未仲裁请求必须在上传边界触发 debug_assert! 而非静默截断。
        let _ = collect_backdrops(&widget_reqs, 1.0);
    }
}
