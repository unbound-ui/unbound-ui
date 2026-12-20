//! 图像、外部纹理、视频表面与 3D 视口控件的延迟发射逻辑。

use super::EmitCtx;
use super::ZResolver;
use crate::AppRuntime;
use crate::Application;
use crate::ImageEmitCtx;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::emit_non_tiled_image_widget;
use crate::make_blur_darken_primitive;
use crate::push_resolved_widget_output;
use crate::record_texture_blur_request;
use crate::resolve_tiling_viewport;
use crate::{CustomLayoutEmitContext, CustomViewportFrameEntry, CustomViewportNodePolicy};
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPayload;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::PrimType;
use unbound_gpu::data::SubElement;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::WidgetOutput;

/// 将 [`crate::CompareDiffBinding`] 解析为真实 Bindless 副槽位并打包 64B `GpuCompareDiffParams`。
///
/// - 副源为外部纹理时查询活跃槽位与线性浮点标记；
/// - 副源为视频表面时标记该表面本帧可见（防止离屏 LRU 驱逐）并查询活跃槽位；
/// - 任一副源句柄无效、未上传首帧、被驱逐或已释放时返回 `None`，调用方自动安全降级跳过对比标志；
/// - 主/副任一源为线性浮点纹理时自动启用线性差值口径并标注对应线性源标志。
fn resolve_compare_diff_binding(
    asset_hub: &mut crate::AssetHub,
    frame_count: u64,
    binding: crate::CompareDiffBinding,
    primary_is_linear_float: bool,
) -> Option<unbound_gpu::GpuCompareDiffParams> {
    let (second_slot, second_is_linear_float) = match binding.secondary {
        crate::CompareSecondarySource::ExternalTexture(handle) => {
            let (slot, _, _) = asset_hub.external_texture_slot(handle)?;
            let is_linear = asset_hub.external_texture_is_linear_float(handle);
            (slot, is_linear)
        }
        crate::CompareSecondarySource::VideoSurface(handle) => {
            asset_hub.mark_video_surface_visible(handle, frame_count);
            let (slot, _, _) = asset_hub.video_surface_slot(handle)?;
            (slot, false)
        }
    };
    let mut params = binding.params;
    if primary_is_linear_float {
        params.primary_linear_source = true;
        params.linear_diff_space = true;
    }
    if second_is_linear_float {
        params.second_linear_source = true;
        params.linear_diff_space = true;
    }
    Some(params.to_gpu_params(second_slot))
}

#[inline]
fn push_compare_diff_entry(
    entries: &mut Vec<unbound_gpu::GpuCompareDiffParams>,
    params: unbound_gpu::GpuCompareDiffParams,
) -> u32 {
    let idx = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    entries.push(params);
    idx
}

impl<A: Application> AppRuntime<A> {
    /// 发射图像控件（支持平铺大纹理与非平铺标准图像路径）。
    #[inline(never)]
    pub(super) fn emit_image(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Image(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut desc = desc.clone();
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 1);
        if desc.tiling_mode != unbound_widgets::TilingMode::None {
            let resolved = match desc.source {
                unbound_widgets::ImageSource::AtlasLayer {
                    layer,
                    natural_size,
                } => Some(unbound_widgets::ResolvedImage {
                    layer,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: natural_size,
                    rotate_ccw90: desc.pre_rotated_cw90,
                }),
                unbound_widgets::ImageSource::Asset(id) => {
                    unbound_widgets::ImageAssetResolver::resolve(&self.asset_hub, id)
                }
            };
            if let Some(image) = resolved {
                let viewport = resolve_tiling_viewport(
                    &self.world,
                    entry.node,
                    desc.rect,
                    desc.tiling_viewport,
                );
                let tile_rect =
                    resolve_tiling_viewport(&self.world, entry.node, desc.rect, desc.tile_rect);
                let opacity = if desc.opacity.is_finite() {
                    desc.opacity.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let resolved_address_mode =
                    if desc.address_mode != unbound_gpu::TextureAddressMode::ClampToEdge {
                        desc.address_mode
                    } else if desc.tiling_mode.supports_hardware_mirror_repeat() {
                        unbound_gpu::TextureAddressMode::MirroredRepeat
                    } else if desc.tiling_mode.supports_hardware_repeat() {
                        unbound_gpu::TextureAddressMode::Repeat
                    } else {
                        unbound_gpu::TextureAddressMode::ClampToEdge
                    };
                let tiled_desc = unbound_widgets::TiledImageDesc {
                    tile_rect,
                    viewport,
                    texture_layer: image.layer,
                    tiling_mode: desc.tiling_mode,
                    address_mode: resolved_address_mode,
                    rotation: desc.rotation,
                    flip_x: desc.flip_x,
                    flip_y: desc.flip_y,
                    sample_uv: Some(image.uv),
                    tint: desc.tint,
                    channel_mask: desc.channel_mask,
                    enable_alpha: desc.enable_alpha,
                    filter: desc.filter,
                    pre_rotated_cw90: image.rotate_ccw90 || desc.pre_rotated_cw90,
                    opacity,
                    z: desc.z,
                    hdr_inspector: desc.hdr_inspector,
                };
                self.collector.push_tiled_image(entry.key, &tiled_desc);
                return;
            }
        }
        let mut emit_ctx = ImageEmitCtx {
            collector: &mut self.collector,
            asset_hub: &self.asset_hub,
            icon_atlas: &mut self.icon_atlas,
            text_ctx: &mut text_ctx,
            icon_motions: &mut self.icon_motions,
            motion_policy: self.ctx.motion_policy,
            texture_blurs: &mut self.last_texture_blurs,
            blur_targets: &mut self.last_blur_primitive_targets,
            raster_scale,
            high_contrast: self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        };
        emit_non_tiled_image_widget(&mut emit_ctx, entry.key, &desc, state);
    }

    /// 发射外部 RGBA8 纹理图像控件（含平铺大纹理、裁剪与背景模糊采集）。
    #[inline(never)]
    pub(super) fn emit_external_image(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::ExternalImage(ext) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let draw_rect = if rect.width() > 0.0 && rect.height() > 0.0 {
            rect
        } else {
            Rect::new(rect.origin.x, rect.origin.y, ext.size.x, ext.size.y)
        };
        let resolved_slot = self.asset_hub.external_texture_slot(ext.handle);
        let is_linear_float = self.asset_hub.external_texture_is_linear_float(ext.handle);
        let is_hardware_srgb = self.asset_hub.external_texture_is_hardware_srgb(ext.handle);
        let display_slot = resolved_slot.map(|(slot, w, h)| {
            if !ext.blur.is_passthrough() {
                let generation = self.asset_hub.source_slot_generation(slot);
                record_texture_blur_request(
                    &mut self.last_texture_blurs,
                    slot,
                    w,
                    h,
                    generation,
                    ext.blur,
                );
                let blurred = self
                    .asset_hub
                    .blurred_texture_slot_with_radius(slot, ext.blur.radius)
                    .unwrap_or(slot);
                (blurred, w, h)
            } else {
                (slot, w, h)
            }
        });
        let sample_uv = ext.sample_uv.or_else(|| {
            let crop = ext.crop_rect?;
            let (_, w, h) = resolved_slot?;
            if w == 0 || h == 0 {
                return None;
            }
            Some(Rect::new(
                crop.origin.x / w as f32,
                crop.origin.y / h as f32,
                crop.size.x / w as f32,
                crop.size.y / h as f32,
            ))
        });
        if ext.tiling_mode != unbound_widgets::TilingMode::None {
            if let Some((slot, _, _)) = display_slot {
                let viewport = resolve_tiling_viewport(
                    &self.world,
                    entry.node,
                    draw_rect,
                    ext.tiling_viewport,
                );
                let tile_rect =
                    resolve_tiling_viewport(&self.world, entry.node, draw_rect, ext.tile_rect);
                let resolved_address_mode =
                    if ext.address_mode != unbound_gpu::TextureAddressMode::ClampToEdge {
                        ext.address_mode
                    } else if ext.tiling_mode.supports_hardware_mirror_repeat() {
                        unbound_gpu::TextureAddressMode::MirroredRepeat
                    } else if ext.tiling_mode.supports_hardware_repeat() {
                        unbound_gpu::TextureAddressMode::Repeat
                    } else {
                        unbound_gpu::TextureAddressMode::ClampToEdge
                    };
                let tiled_desc = unbound_widgets::TiledImageDesc {
                    tile_rect,
                    viewport,
                    texture_layer: slot,
                    tiling_mode: ext.tiling_mode,
                    address_mode: resolved_address_mode,
                    rotation: ext.rotation,
                    flip_x: ext.flip_x,
                    flip_y: ext.flip_y,
                    sample_uv,
                    tint: ext.tint,
                    channel_mask: ext.channel_mask,
                    enable_alpha: ext.enable_alpha,
                    filter: ext.filter,
                    pre_rotated_cw90: false,
                    opacity: ext.opacity.clamp(0.0, 1.0),
                    z: ZResolver::resolve_leaf(entry.z_base, entry.depth_z, ext.z),
                    hdr_inspector: ext.hdr_inspector,
                };
                let prim_start = self.collector.primitives.len();
                let payload_start = self.collector.payloads.len();
                self.collector.push_tiled_image(entry.key, &tiled_desc);
                if is_linear_float || is_hardware_srgb {
                    for payload in &mut self.collector.payloads[payload_start..] {
                        if is_linear_float {
                            *payload = payload.with_image_linear_input(true);
                        }
                        if is_hardware_srgb {
                            *payload = payload.with_image_linear_source(true);
                        }
                    }
                }
                if let Some(binding) = ext.compare_diff
                    && self.collector.primitives[prim_start..]
                        .iter()
                        .any(|prim| prim.prim_type() == PrimType::Image)
                    && let Some(gpu_params) = resolve_compare_diff_binding(
                        &mut self.asset_hub,
                        self.frame_count,
                        binding,
                        is_linear_float,
                    )
                {
                    let cmp_idx =
                        push_compare_diff_entry(&mut self.compare_diff_params, gpu_params);
                    for prim in &self.collector.primitives[prim_start..] {
                        if prim.prim_type() == PrimType::Image {
                            if let Some(payload) = self
                                .collector
                                .payloads
                                .get_mut(prim.extra_payload_idx as usize)
                            {
                                *payload = payload.with_compare_diff_idx(cmp_idx);
                            }
                        }
                    }
                }
                if !ext.blur.is_passthrough() {
                    if let Some((src_slot, _, _)) = resolved_slot {
                        let blur_key = unbound_gpu::TextureBlurSourceKey::full_with_radius(
                            src_slot,
                            ext.blur.radius,
                        );
                        for idx in prim_start..self.collector.primitives.len() {
                            self.last_blur_primitive_targets.push((idx, blur_key, None));
                        }
                    }
                }
                return;
            }
        }
        let mut desc = if let Some((slot, w, h)) = display_slot {
            unbound_widgets::ImageDesc::new(draw_rect, Vec2::new(w as f32, h as f32), slot)
        } else {
            unbound_widgets::ImageDesc::new(draw_rect, ext.size, 0)
                .with_asset(unbound_asset::AssetId(0))
        };
        desc.fit = ext.fit;
        desc.radius = ext.radius;
        desc.border_width = ext.border_width;
        desc.border_color = ext.border_color;
        desc.tint = ext.tint;
        desc.channel_mask = ext.channel_mask;
        desc.enable_alpha = ext.enable_alpha;
        desc.filter = ext.filter;
        desc.interactive = ext.interactive;
        desc.sample_uv = sample_uv;
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, ext.z, 1);
        desc.hdr_inspector = ext.hdr_inspector;
        desc.no_aa = ext.no_aa;
        let mut out =
            unbound_widgets::emit_image_with_assets(entry.key, &desc, state, &self.asset_hub);
        if is_linear_float || is_hardware_srgb {
            for primitive in &out.primitives {
                if primitive.prim_type() == PrimType::Image {
                    if let Some(payload) =
                        out.payloads.get_mut(primitive.extra_payload_idx as usize)
                    {
                        if is_linear_float {
                            *payload = payload.with_image_linear_input(true);
                        }
                        if is_hardware_srgb {
                            *payload = payload.with_image_linear_source(true);
                        }
                    }
                }
            }
        }
        if display_slot.is_some()
            && let Some(binding) = ext.compare_diff
            && out
                .primitives
                .iter()
                .any(|primitive| primitive.prim_type() == PrimType::Image)
            && let Some(gpu_params) = resolve_compare_diff_binding(
                &mut self.asset_hub,
                self.frame_count,
                binding,
                is_linear_float,
            )
        {
            let cmp_idx = push_compare_diff_entry(&mut self.compare_diff_params, gpu_params);
            for primitive in &out.primitives {
                if primitive.prim_type() == PrimType::Image {
                    if let Some(payload) =
                        out.payloads.get_mut(primitive.extra_payload_idx as usize)
                    {
                        *payload = payload.with_compare_diff_idx(cmp_idx);
                    }
                }
            }
        }
        let ext_alpha = if ext.opacity.is_finite() {
            ext.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if ext_alpha < 1.0 {
            for primitive in &mut out.primitives {
                let scaled = (primitive.opacity() * ext_alpha).clamp(0.0, 1.0);
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), scaled);
            }
        }
        if let Some(darken) = make_blur_darken_primitive(
            draw_rect,
            ext.radius,
            ext.blur,
            desc.z.saturating_add(1),
            ext_alpha,
        ) {
            out.primitives.push(darken);
        }
        let has_local_tf =
            (ext.rotation.abs() > 1e-6 && ext.rotation.is_finite()) || ext.flip_x || ext.flip_y;
        if has_local_tf {
            let scale = Vec2::new(
                if ext.flip_x { -1.0 } else { 1.0 },
                if ext.flip_y { -1.0 } else { 1.0 },
            );
            let affine =
                unbound_math::Affine2::around(draw_rect.center(), scale, ext.rotation, Vec2::ZERO);
            self.collector
                .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
        }
        let prim_start = self.collector.primitives.len();
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        if !ext.blur.is_passthrough() {
            if let Some((src_slot, _, _)) = resolved_slot {
                let blur_key =
                    unbound_gpu::TextureBlurSourceKey::full_with_radius(src_slot, ext.blur.radius);
                for idx in prim_start..self.collector.primitives.len() {
                    self.last_blur_primitive_targets.push((idx, blur_key, None));
                }
            }
        }
        if has_local_tf {
            self.collector.pop_transform();
        }
    }

    /// 发射 Win11 设置实时预览卡，从 `AssetHub` 解析真实壁纸图与共享视频表面句柄。
    #[inline(never)]
    pub(super) fn emit_settings_preview_card(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::SettingsPreviewCard(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        if !rect.width().is_finite()
            || !rect.height().is_finite()
            || rect.width() <= 0.0
            || rect.height() <= 0.0
        {
            return;
        }
        let mut resolved_video = None;
        let mut resolved_video_blurred = None;
        if let unbound_widgets::PreviewBackdropVisual::VideoSurface(handle) = desc.backdrop_visual {
            self.asset_hub
                .mark_video_surface_visible(handle, self.frame_count);
            if let Some((slot, w, h)) = self.asset_hub.video_surface_slot(handle) {
                let video_img = unbound_widgets::ResolvedImage {
                    layer: slot,
                    uv: Rect::new(0.0, 0.0, 1.0, 1.0),
                    size: Vec2::new(w as f32, h as f32),
                    rotate_ccw90: false,
                };
                resolved_video = Some(video_img);
                let blur_radius = resolve_preview_video_blur_radius(desc);
                if blur_radius > 0.0 {
                    let generation = self.asset_hub.source_slot_generation(slot);
                    let blur = unbound_gpu::TextureBlurParams::new(blur_radius);
                    record_texture_blur_request(
                        &mut self.last_texture_blurs,
                        slot,
                        w,
                        h,
                        generation,
                        blur,
                    );
                    if let Some(blur_slot) = self
                        .asset_hub
                        .blurred_texture_slot_with_radius_and_tier(
                            slot,
                            blur.radius,
                            blur.quality_tier,
                        )
                        .or_else(|| {
                            self.asset_hub
                                .previous_blurred_texture_slot_for_source(slot)
                        })
                    {
                        resolved_video_blurred = Some(unbound_widgets::ResolvedImage {
                            layer: blur_slot,
                            ..video_img
                        });
                    }
                }
            }
        }
        let mut desc = desc.clone();
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 4);
        let output = unbound_widgets::render_settings_preview_card_with_assets(
            &desc,
            rect,
            Some(&self.asset_hub),
            resolved_video,
            resolved_video_blurred,
        );
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale: ctx.raster_scale,
            caret_blink_visible: true,
        };
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            ctx.raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 发射声明式视频表面控件（含未就绪占位与模糊目标记录）。
    #[inline(never)]
    pub(super) fn emit_video_surface(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::VideoSurface(desc) = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        // 零宽或零高退化布局矩形直接安全跳过，避免产生除零或退化图元。
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return;
        }
        self.asset_hub
            .mark_video_surface_visible(desc.handle, self.frame_count);
        let alpha = desc.opacity.clamp(0.0, 1.0);
        let z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 1);
        if desc.tiling_mode != unbound_widgets::TilingMode::None {
            if let Some((slot, w, h)) = self.asset_hub.video_surface_slot(desc.handle) {
                let display_slot = if !desc.blur.is_passthrough() {
                    let generation = self.asset_hub.source_slot_generation(slot);
                    record_texture_blur_request(
                        &mut self.last_texture_blurs,
                        slot,
                        w,
                        h,
                        generation,
                        desc.blur,
                    );
                    let Some(blurred_slot) = self
                        .asset_hub
                        .blurred_texture_slot_with_radius_and_tier(
                            slot,
                            desc.blur.radius,
                            desc.blur.quality_tier,
                        )
                        .or_else(|| {
                            self.asset_hub
                                .previous_blurred_texture_slot_for_source(slot)
                        })
                    else {
                        // 首帧尚无任何模糊输出槽位：跳过绘制以避免闪现清晰原视频帧，
                        // 待同帧/下一帧模糊结果提交后由 `request_redraw` 补绘。
                        return;
                    };
                    blurred_slot
                } else {
                    slot
                };
                let draw_rect = if rect.width() > 0.0 && rect.height() > 0.0 {
                    rect
                } else {
                    Rect::new(rect.origin.x, rect.origin.y, desc.size.x, desc.size.y)
                };
                let viewport = resolve_tiling_viewport(
                    &self.world,
                    entry.node,
                    draw_rect,
                    desc.tiling_viewport,
                );
                let tile_rect =
                    resolve_tiling_viewport(&self.world, entry.node, draw_rect, desc.tile_rect);
                let resolved_address_mode = if desc.tiling_mode.supports_hardware_mirror_repeat() {
                    unbound_gpu::TextureAddressMode::MirroredRepeat
                } else if desc.tiling_mode.supports_hardware_repeat() {
                    unbound_gpu::TextureAddressMode::Repeat
                } else {
                    unbound_gpu::TextureAddressMode::ClampToEdge
                };
                let tiled_desc = unbound_widgets::TiledImageDesc {
                    tile_rect,
                    viewport,
                    texture_layer: display_slot,
                    tiling_mode: desc.tiling_mode,
                    address_mode: resolved_address_mode,
                    rotation: desc.rotation,
                    flip_x: desc.flip_x,
                    flip_y: desc.flip_y,
                    sample_uv: desc.sample_uv,
                    tint: desc.tint,
                    channel_mask: desc.channel_mask,
                    enable_alpha: desc.enable_alpha,
                    filter: unbound_gpu::ExternalTextureFilter::Bilinear,
                    pre_rotated_cw90: false,
                    opacity: alpha,
                    z,
                    hdr_inspector: None,
                };
                let prim_start = self.collector.primitives.len();
                self.collector.push_tiled_image(entry.key, &tiled_desc);
                if let Some(binding) = desc.compare_diff
                    && self.collector.primitives[prim_start..]
                        .iter()
                        .any(|prim| prim.prim_type() == PrimType::Image)
                    && let Some(gpu_params) = resolve_compare_diff_binding(
                        &mut self.asset_hub,
                        self.frame_count,
                        binding,
                        false,
                    )
                {
                    let cmp_idx =
                        push_compare_diff_entry(&mut self.compare_diff_params, gpu_params);
                    for prim in &self.collector.primitives[prim_start..] {
                        if prim.prim_type() == PrimType::Image {
                            if let Some(payload) = self
                                .collector
                                .payloads
                                .get_mut(prim.extra_payload_idx as usize)
                            {
                                *payload = payload.with_compare_diff_idx(cmp_idx);
                            }
                        }
                    }
                }
                if !desc.blur.is_passthrough() {
                    let blur_key = unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                        slot,
                        desc.blur.radius,
                        desc.blur.quality_tier,
                    );
                    for idx in prim_start..self.collector.primitives.len() {
                        self.last_blur_primitive_targets.push((idx, blur_key, None));
                    }
                }
                return;
            }
        }
        let display_target =
            self.asset_hub
                .video_surface_slot(desc.handle)
                .and_then(|(slot, w, h)| {
                    if !desc.blur.is_passthrough() {
                        let generation = self.asset_hub.source_slot_generation(slot);
                        record_texture_blur_request(
                            &mut self.last_texture_blurs,
                            slot,
                            w,
                            h,
                            generation,
                            desc.blur,
                        );
                        let blurred_slot = self
                            .asset_hub
                            .blurred_texture_slot_with_radius_and_tier(
                                slot,
                                desc.blur.radius,
                                desc.blur.quality_tier,
                            )
                            .or_else(|| {
                                self.asset_hub
                                    .previous_blurred_texture_slot_for_source(slot)
                            })?;
                        Some((blurred_slot, w, h))
                    } else {
                        Some((slot, w, h))
                    }
                });
        let mut out = if let Some((display_slot, w, h)) = display_target {
            let mut img =
                unbound_widgets::ImageDesc::new(rect, Vec2::new(w as f32, h as f32), display_slot)
                    .with_fit(desc.fit)
                    .with_radii(desc.radius)
                    .with_border(desc.border_width, desc.border_color);
            img.tint = desc.tint;
            img.sample_uv = desc.sample_uv;
            img.z = z;
            img.channel_mask = desc.channel_mask;
            img.enable_alpha = desc.enable_alpha;
            img.interactive = desc.interactive;
            img.no_aa = desc.no_aa;
            if let Some(alt) = &desc.alt {
                img.alt = alt.clone();
            }
            let mut img_out =
                unbound_widgets::emit_image_with_assets(entry.key, &img, state, &self.asset_hub);
            if let Some(binding) = desc.compare_diff
                && img_out
                    .primitives
                    .iter()
                    .any(|primitive| primitive.prim_type() == PrimType::Image)
                && let Some(gpu_params) = resolve_compare_diff_binding(
                    &mut self.asset_hub,
                    self.frame_count,
                    binding,
                    false,
                )
            {
                let cmp_idx = push_compare_diff_entry(&mut self.compare_diff_params, gpu_params);
                for primitive in &img_out.primitives {
                    if primitive.prim_type() == PrimType::Image {
                        if let Some(payload) = img_out
                            .payloads
                            .get_mut(primitive.extra_payload_idx as usize)
                        {
                            *payload = payload.with_compare_diff_idx(cmp_idx);
                        }
                    }
                }
            }
            img_out
        } else {
            // 无效句柄、首帧未到、被驱逐或已释放时发射受控圆角占位图元，绝不采样未初始化槽位。
            let mut primitives = Vec::with_capacity(2);
            let mut payloads = Vec::with_capacity(1);
            let bg = unbound_widgets::primitive::instance(
                rect,
                desc.radius,
                desc.placeholder_color,
                unbound_theme::Token::NONE,
                0.0,
                0.0,
                PrimType::RoundedRect,
                SubElement::Background,
                z,
            );
            primitives.push(bg);
            payloads.push(GpuPayload {
                p0: [0.0; 2],
                p1: [0.0; 2],
                p2: [0.0, 0.0],
                line_width: 0.0,
                extra: 0,
                flags: 0,
                _reserved: [0; 3],
            });
            if desc.border_width > 0.0 && desc.border_color != unbound_theme::Token::NONE {
                primitives.push(unbound_widgets::primitive::instance(
                    rect,
                    desc.radius,
                    unbound_theme::Token::NONE,
                    desc.border_color,
                    desc.border_width,
                    0.0,
                    PrimType::RoundedRect,
                    SubElement::Border,
                    z,
                ));
            }
            let hit = (desc.interactive && !state.disabled).then(|| {
                unbound_input::HitRegion::new(
                    entry.key,
                    unbound_widgets::image::IMAGE_LAYER,
                    u32::from(z),
                    rect,
                )
                .with_shape(unbound_input::Shape::Rounded {
                    radii: desc.radius,
                    corner_n: 2.0,
                })
            });
            let mut a11y = A11yNode::new(Role::Image, desc.alt.clone().unwrap_or_default(), rect)
                .disabled(state.disabled);
            if desc.interactive {
                a11y = a11y.clickable();
            }
            WidgetOutput {
                primitives,
                payloads,
                hit,
                a11y: Some(a11y),
                focusable: false,
                ..Default::default()
            }
        };
        if alpha < 1.0 {
            for primitive in &mut out.primitives {
                primitive.z_and_opacity =
                    GpuPrimitiveInstance::pack_z_opacity(primitive.depth_u16(), alpha);
            }
        }
        if let Some(darken) =
            make_blur_darken_primitive(rect, desc.radius, desc.blur, z.saturating_add(1), alpha)
        {
            out.primitives.push(darken);
        }
        let has_local_tf =
            (desc.rotation.abs() > 1e-6 && desc.rotation.is_finite()) || desc.flip_x || desc.flip_y;
        if has_local_tf {
            let scale = Vec2::new(
                if desc.flip_x { -1.0 } else { 1.0 },
                if desc.flip_y { -1.0 } else { 1.0 },
            );
            let affine =
                unbound_math::Affine2::around(rect.center(), scale, desc.rotation, Vec2::ZERO);
            self.collector
                .push_transform(unbound_gpu::GpuTransform::from_affine(affine));
        }
        let prim_start = self.collector.primitives.len();
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
        if !desc.blur.is_passthrough() {
            if let Some((src_slot, _, _)) = self.asset_hub.video_surface_slot(desc.handle) {
                let blur_key = unbound_gpu::TextureBlurSourceKey::full_with_radius_and_tier(
                    src_slot,
                    desc.blur.radius,
                    desc.blur.quality_tier,
                );
                for idx in prim_start..self.collector.primitives.len() {
                    self.last_blur_primitive_targets.push((idx, blur_key, None));
                }
            }
        }
        if has_local_tf {
            self.collector.pop_transform();
        }
    }

    /// 发射 3D 视口控件并登记本帧视口同步元数据。
    /// 发射领域无关的通用外部 GPU 视口控件并登记本帧视口同步元数据与输入仲裁策略。
    #[inline(never)]
    pub(super) fn emit_custom_viewport(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::CustomViewport(spec) = &entry.spec else {
            return;
        };
        let crate::CustomViewportSpec {
            viewport_id,
            size,
            radius,
            border_width,
            border_color,
            tint,
            opacity,
            render_scale,
            placeholder_color,
            fallback_external_texture,
            texture_slot,
            interactive,
            suppress_middle_auto_scroll,
            consume_wheel,
            cursor,
            alt,
            z,
        } = spec.as_ref();
        let rect = ctx.rect;
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let effective_scale = self.ctx.effective_scale();
        let effective_render_scale = unbound_gpu::clamp_render_scale(
            self.custom_viewport_render_scale_overrides
                .get(viewport_id)
                .copied()
                .unwrap_or(*render_scale),
        );
        let physical_size = unbound_gpu::compute_viewport_physical_extent(
            rect.size.x,
            rect.size.y,
            effective_scale,
            effective_render_scale,
        );
        if let Some(phys) = physical_size {
            let resolved_slot = self
                .custom_viewport_slots
                .get(viewport_id)
                .copied()
                .or(*texture_slot)
                .or_else(|| {
                    fallback_external_texture.and_then(|handle| {
                        self.asset_hub
                            .external_texture_slot(handle)
                            .map(|(slot, _, _)| slot)
                    })
                });
            let band_max = crate::z_band_for_base(entry.z_base).max();
            let resolved_desc = unbound_widgets::CustomViewportDesc {
                viewport_id: *viewport_id,
                size: *size,
                radius: *radius,
                border_width: *border_width,
                border_color: *border_color,
                tint: *tint,
                opacity: *opacity,
                render_scale: effective_render_scale,
                placeholder_color: *placeholder_color,
                fallback_external_texture: fallback_external_texture.map(|h| h.0),
                texture_slot: resolved_slot,
                interactive: *interactive,
                suppress_middle_auto_scroll: *suppress_middle_auto_scroll,
                consume_wheel: *consume_wheel,
                cursor: *cursor,
                alt: alt.as_str(),
                z: ZResolver::resolve_custom_viewport(entry.z_base, *z, band_max),
            };
            let mut out =
                unbound_widgets::emit_custom_viewport(entry.key, rect, &resolved_desc, state);
            if ZResolver::is_portal(entry.z_base) {
                if let Some(hit) = out.hit.as_mut() {
                    hit.layer = unbound_input::PORTAL_LAYER;
                }
                for sub_hit in &mut out.sub_hits {
                    sub_hit.layer = unbound_input::PORTAL_LAYER;
                }
            }
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                out,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
            self.custom_viewport_nodes.insert(
                entry.key,
                CustomViewportNodePolicy {
                    viewport_id: *viewport_id,
                    interactive: *interactive,
                    suppress_middle_auto_scroll: *suppress_middle_auto_scroll,
                    consume_wheel: *consume_wheel,
                },
            );
            self.custom_viewport_last_entries
                .push(CustomViewportFrameEntry {
                    viewport_id: *viewport_id,
                    logical_rect: rect,
                    physical_size: Some(phys),
                    render_scale: effective_render_scale,
                    effective_scale,
                    fallback_external_texture: *fallback_external_texture,
                });
            let prev = self
                .custom_viewport_last_physical
                .insert(*viewport_id, phys);
            if prev != Some(phys) {
                self.custom_viewport_frame_resize_count =
                    self.custom_viewport_frame_resize_count.saturating_add(1);
            }
        }
    }

    /// 发射通用布局回调自定义控件（在 Taffy 求解出矩形后回调外部闭包产出 `WidgetOutput`）。
    #[inline(never)]
    pub(super) fn emit_custom_layout_widget(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::CustomLayoutWidget { emitter, z_offset } = &entry.spec else {
            return;
        };
        let raster_scale = ctx.raster_scale;
        let band_max = crate::z_band_for_base(entry.z_base).max();
        let effective_z_base =
            ZResolver::resolve_custom_layout_z_base(entry.z_base, *z_offset, band_max);
        let emit_ctx = CustomLayoutEmitContext {
            key: entry.key,
            rect: ctx.rect,
            state: ctx.state,
            theme: self.ctx.theme,
            effective_scale: self.ctx.effective_scale(),
            z_base: effective_z_base,
        };
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let mut out = emitter.emit(&emit_ctx, &mut text_ctx);
        if *z_offset > 0 || ZResolver::is_portal(entry.z_base) {
            let floor_z = effective_z_base;
            for prim in &mut out.primitives {
                if prim.depth_u16() < floor_z {
                    prim.z_and_opacity = unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(
                        floor_z,
                        prim.opacity(),
                    );
                }
            }
            for cmd in &mut out.icons {
                if cmd.options.z < floor_z {
                    cmd.options.z = floor_z;
                }
            }
            if let Some(hit) = out.hit.as_mut() {
                if hit.z < u32::from(floor_z) {
                    hit.z = u32::from(floor_z);
                }
            }
            for sub_hit in &mut out.sub_hits {
                if sub_hit.z < u32::from(floor_z) {
                    sub_hit.z = u32::from(floor_z);
                }
            }
        }
        if ZResolver::is_portal(entry.z_base) {
            if let Some(hit) = out.hit.as_mut() {
                hit.layer = unbound_input::PORTAL_LAYER;
            }
            for sub_hit in &mut out.sub_hits {
                sub_hit.layer = unbound_input::PORTAL_LAYER;
            }
        }
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }
}

/// 计算设置预览卡中共享视频表面的独立模糊半径（ADR-0091 严格二选一契约）。
///
/// 仅当处于自定义媒体模式（`Picture` / `Slideshow` / `Video`）、允许透明、表面材质启用透明、
/// 非单高对比主题且 `blur_strength > 0.0` 时返回正模糊半径；否则返回 `0.0` 以跳过 GPU 模糊请求。
fn resolve_preview_video_blur_radius(desc: &unbound_widgets::SettingsPreviewCardDesc) -> f32 {
    if !desc.background_mode.is_custom_media()
        || !desc.transparency_enabled
        || !desc.surface_style.uses_transparency()
        || matches!(
            desc.theme_mode,
            unbound_widgets::PreviewThemeMode::Single(unbound_theme::ThemeKind::HighContrast)
        )
    {
        return 0.0;
    }
    unbound_theme::background_blur_radius(desc.blur_strength)
}

#[cfg(test)]
mod preview_video_blur_tests {
    use unbound_math::Color;
    use unbound_theme::{BackdropPreferenceKind, BackgroundMode, SurfaceStyle, ThemeKind};
    use unbound_widgets::SettingsPreviewCardDesc;

    use super::resolve_preview_video_blur_radius;

    #[test]
    fn video_preview_blur_is_zero_by_default_and_gates_on_custom_media_and_blur_strength() {
        let default_video =
            SettingsPreviewCardDesc::new(ThemeKind::Dark, Color::from_hex(0x00_78D4))
                .with_background_mode(BackgroundMode::Video)
                .with_backdrop_kind(BackdropPreferenceKind::Mica);
        assert_eq!(resolve_preview_video_blur_radius(&default_video), 0.0);

        let blurred_video = default_video
            .clone()
            .with_backdrop_kind(BackdropPreferenceKind::None)
            .with_blur_strength(0.5);
        assert!(resolve_preview_video_blur_radius(&blurred_video) > 0.0);

        // 非自定义媒体模式即使设置 blur_strength 也不触发模糊请求。
        for non_media in [BackgroundMode::FollowDesktop, BackgroundMode::SolidColor] {
            let desc = blurred_video.clone().with_background_mode(non_media);
            assert_eq!(resolve_preview_video_blur_radius(&desc), 0.0);
        }

        // 高对比度、关闭系统透明或不透明表面风格下不触发模糊请求。
        assert_eq!(
            resolve_preview_video_blur_radius(&blurred_video.clone().with_transparency(false)),
            0.0
        );
        assert_eq!(
            resolve_preview_video_blur_radius(
                &blurred_video
                    .clone()
                    .with_surface_style(SurfaceStyle::Solid)
            ),
            0.0
        );
        let hc_video =
            SettingsPreviewCardDesc::new(ThemeKind::HighContrast, Color::from_hex(0x00_78D4))
                .with_background_mode(BackgroundMode::Video)
                .with_blur_strength(0.8);
        assert_eq!(resolve_preview_video_blur_radius(&hc_video), 0.0);
    }
}
