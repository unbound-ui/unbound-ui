//! 画布绘制列表、瓦片直通层、变换 Gizmo 与缩略小地图的延迟发射逻辑。

use super::EmitCtx;
use super::ZResolver;
use crate::AppRuntime;
use crate::Application;
use crate::ExternalTextureHandle;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::ExternalTextureFilter;
use unbound_gpu::ImageChannelMask;
use unbound_math::Rect;
use unbound_widgets::CanvasTileTexture;
use unbound_widgets::Draw2dCommand;

impl<A: Application> AppRuntime<A> {
    /// 发射变换 Gizmo 控件及其拖拽预览与吸附参考线。
    #[inline(never)]
    pub(super) fn emit_gizmo(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Gizmo {
            desc,
            preview,
            guides,
        } = &entry.spec
        else {
            return;
        };
        let state = ctx.state;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let resolved = *desc;
        let active_bounds = preview.map_or(resolved.bounds, |(_, b)| b);
        let size_glyphs = if resolved.show_size {
            let label = format!("{:.0} x {:.0}", active_bounds.size.x, active_bounds.size.y);
            let bubble = resolved.size_bubble_rect(96.0);
            text_ctx.shape_line(
                &label,
                bubble,
                11.0,
                unbound_text::TextStyle::default().weight,
                unbound_widgets::AlignX::Center,
                unbound_widgets::AlignY::Middle,
            )
        } else {
            Vec::new()
        };
        let mut gizmo_out = unbound_widgets::emit_gizmo(
            entry.key,
            &resolved,
            *preview,
            guides,
            &size_glyphs,
            state,
        );
        gizmo_out
            .output
            .sub_hits
            .extend(gizmo_out.hits.into_iter().map(|(_, hit)| hit));
        let output = ZResolver::apply_widget_output(gizmo_out.output, entry.z_base, entry.depth_z);
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            output,
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 发射缩略导航小地图控件。
    #[inline(never)]
    pub(super) fn emit_minimap(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Minimap { desc, items } = &entry.spec else {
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
        let mut desc = *desc;
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        desc.z = ZResolver::resolve_leaf_with_headroom(entry.z_base, entry.depth_z, desc.z, 4);
        let mm_state = self
            .widget_state
            .borrow()
            .get::<unbound_widgets::MinimapState>(entry.key)
            .copied()
            .unwrap_or_else(unbound_widgets::MinimapState::new);
        let (mut out, hit) =
            unbound_widgets::emit_minimap(entry.key, &desc, items, &mm_state, state);
        if out.hit.is_none() {
            out.hit = Some(hit);
        }
        ZResolver::ensure_portal_hit_layer(&mut out, entry.z_base);
        if out.a11y.is_none() {
            out.a11y = Some(A11yNode::new(Role::Region, "Minimap", desc.rect));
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

    /// 发射轻量级 2D 批量绘制列表。
    #[inline(never)]
    pub(super) fn emit_canvas_draw_list(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::CanvasDrawList {
            commands,
            bounds_hint: _,
            clip,
            depth_z,
            pass_layer,
            chunk_id,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let draw_z = ZResolver::resolve_leaf(entry.z_base, entry.depth_z, *depth_z);
        let needs_asset_resolve = commands.iter().any(|cmd| {
            matches!(
                cmd,
                Draw2dCommand::ExternalImage { .. } | Draw2dCommand::AssetImage { .. }
            )
        });
        let output = if needs_asset_resolve {
            let mut resolved = Vec::with_capacity(commands.len());
            let mut linear_float_slots = Vec::new();
            let mut hardware_srgb_slots = Vec::new();
            for cmd in commands {
                match cmd {
                    Draw2dCommand::ExternalImage {
                        rect: img_rect,
                        handle,
                        uv_rect,
                        radius,
                        opacity,
                        transform,
                        channel_mask,
                        enable_alpha,
                        filter,
                        halo_uv,
                        rotate_ccw90,
                        hdr_inspector,
                    } => {
                        let ext_handle = ExternalTextureHandle(*handle);
                        if let Some((slot, _, _)) = self.asset_hub.external_texture_slot(ext_handle)
                        {
                            if self.asset_hub.external_texture_is_linear_float(ext_handle) {
                                linear_float_slots.push(slot);
                            }
                            if self.asset_hub.external_texture_is_hardware_srgb(ext_handle) {
                                hardware_srgb_slots.push(slot);
                            }
                            resolved.push(Draw2dCommand::ExternalImage {
                                rect: *img_rect,
                                handle: u64::from(slot),
                                uv_rect: *uv_rect,
                                radius: *radius,
                                opacity: *opacity,
                                transform: *transform,
                                channel_mask: *channel_mask,
                                enable_alpha: *enable_alpha,
                                filter: *filter,
                                halo_uv: *halo_uv,
                                rotate_ccw90: *rotate_ccw90,
                                hdr_inspector: *hdr_inspector,
                            });
                        }
                    }
                    Draw2dCommand::AssetImage {
                        rect: img_rect,
                        asset_id,
                        uv_rect,
                        radius,
                        opacity,
                    } => {
                        if let Ok(raw_id) = u32::try_from(*asset_id) {
                            if let Some(resolved_img) =
                                unbound_widgets::image::ImageAssetResolver::resolve(
                                    &self.asset_hub,
                                    unbound_asset::AssetId(raw_id),
                                )
                            {
                                let [su0, sv0, su1, sv1] = if resolved_img.rotate_ccw90 {
                                    [1.0 - uv_rect[3], uv_rect[0], 1.0 - uv_rect[1], uv_rect[2]]
                                } else {
                                    *uv_rect
                                };
                                let u0 = resolved_img.uv.origin.x + resolved_img.uv.width() * su0;
                                let v0 = resolved_img.uv.origin.y + resolved_img.uv.height() * sv0;
                                let u1 = resolved_img.uv.origin.x + resolved_img.uv.width() * su1;
                                let v1 = resolved_img.uv.origin.y + resolved_img.uv.height() * sv1;
                                resolved.push(Draw2dCommand::ExternalImage {
                                    rect: *img_rect,
                                    handle: u64::from(resolved_img.layer),
                                    uv_rect: [u0, v0, u1, v1],
                                    radius: *radius,
                                    opacity: *opacity,
                                    transform: None,
                                    channel_mask: ImageChannelMask::Rgba,
                                    enable_alpha: true,
                                    filter: ExternalTextureFilter::Bilinear,
                                    halo_uv: false,
                                    rotate_ccw90: resolved_img.rotate_ccw90,
                                    hdr_inspector: None,
                                });
                            }
                        }
                    }
                    other => resolved.push(other.clone()),
                }
            }
            let emit_bounds = if *pass_layer == unbound_gpu::data::PassLayer::Canvas {
                Rect::new(0.0, 0.0, rect.width().max(1.0), rect.height().max(1.0))
            } else {
                rect
            };
            let mut out = unbound_widgets::emit_draw_list_in_layer_with_text(
                emit_bounds,
                &resolved,
                draw_z,
                *clip,
                *pass_layer,
                *chunk_id,
                &mut text_ctx,
            );
            if !linear_float_slots.is_empty() || !hardware_srgb_slots.is_empty() {
                for prim in &out.primitives {
                    if prim.prim_type() == unbound_gpu::data::PrimType::Image {
                        let is_lf = linear_float_slots.contains(&prim.border_token_or_tex);
                        let is_hw_srgb = hardware_srgb_slots.contains(&prim.border_token_or_tex);
                        if (is_lf || is_hw_srgb)
                            && let Some(payload) =
                                out.payloads.get_mut(prim.extra_payload_idx as usize)
                        {
                            if is_lf {
                                *payload = payload.with_image_linear_input(true);
                            }
                            if is_hw_srgb {
                                *payload = payload.with_image_linear_source(true);
                            }
                        }
                    }
                }
            }
            out
        } else {
            let emit_bounds = if *pass_layer == unbound_gpu::data::PassLayer::Canvas {
                Rect::new(0.0, 0.0, rect.width().max(1.0), rect.height().max(1.0))
            } else {
                rect
            };
            unbound_widgets::emit_draw_list_in_layer_with_text(
                emit_bounds,
                commands,
                draw_z,
                *clip,
                *pass_layer,
                *chunk_id,
                &mut text_ctx,
            )
        };
        if !output.primitives.is_empty() {
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                output,
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
        // 交互式或可聚焦的 `CanvasDrawList` 若未显式声明语义，补齐默认 `Role::Region`
        // 语义节点（调用方若通过 `declare_semantics` 显式声明，将在随后的
        // `apply_semantic_intents` 中覆盖本默认值）。
        if entry.key != 0 {
            if let Some(node_data) = self.world.get(entry.node) {
                let interactive = node_data.desc.has(unbound_abi::NodeFlags::INTERACTIVE);
                let focusable = node_data.desc.has(unbound_abi::NodeFlags::FOCUSABLE);
                if (interactive || focusable) && self.collector.semantics.get(entry.key).is_none() {
                    let mut actions = unbound_a11y::A11yActions::default();
                    if interactive {
                        actions.insert(unbound_a11y::A11yAction::Click);
                    }
                    if focusable {
                        actions.insert(unbound_a11y::A11yAction::Focus);
                    }
                    let mut a11y = A11yNode::new(Role::Region, "Canvas", rect);
                    a11y.focusable = focusable;
                    a11y.actions = actions;
                    self.collector.upsert_semantic(entry.key, a11y);
                }
            }
        }
    }

    /// 发射零 Taffy 节点画布瓦片直通层。
    #[inline(never)]
    pub(super) fn emit_canvas_tile_layer(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::CanvasTileLayer {
            tiles,
            clip,
            depth_z,
            pass_layer,
            chunk_id,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        let draw_z = ZResolver::resolve_leaf(entry.z_base, entry.depth_z, *depth_z);
        let mut resolved = Vec::with_capacity(tiles.len());
        for tile in tiles {
            match tile.texture {
                CanvasTileTexture::External(raw_handle) => {
                    if let Some((slot, _, _)) = self
                        .asset_hub
                        .external_texture_slot(ExternalTextureHandle(raw_handle))
                    {
                        let mut mapped = *tile;
                        mapped.texture = CanvasTileTexture::External(u64::from(slot));
                        resolved.push(mapped);
                    }
                }
                CanvasTileTexture::Asset(raw_asset) => {
                    if let Ok(raw_id) = u32::try_from(raw_asset) {
                        if let Some(resolved_img) =
                            unbound_widgets::image::ImageAssetResolver::resolve(
                                &self.asset_hub,
                                unbound_asset::AssetId(raw_id),
                            )
                        {
                            let u0 = resolved_img.uv.origin.x
                                + resolved_img.uv.width() * tile.uv_rect[0];
                            let v0 = resolved_img.uv.origin.y
                                + resolved_img.uv.height() * tile.uv_rect[1];
                            let u1 = resolved_img.uv.origin.x
                                + resolved_img.uv.width() * tile.uv_rect[2];
                            let v1 = resolved_img.uv.origin.y
                                + resolved_img.uv.height() * tile.uv_rect[3];
                            let mut mapped = *tile;
                            mapped.texture =
                                CanvasTileTexture::External(u64::from(resolved_img.layer));
                            mapped.uv_rect = [u0, v0, u1, v1];
                            mapped.halo_uv = false;
                            resolved.push(mapped);
                        }
                    }
                }
                CanvasTileTexture::BindlessSlot(slot) => {
                    let mut mapped = *tile;
                    mapped.texture = CanvasTileTexture::BindlessSlot(slot);
                    resolved.push(mapped);
                }
            }
        }
        if !resolved.is_empty() {
            let emit_bounds = if *pass_layer == unbound_gpu::data::PassLayer::Canvas {
                Rect::new(0.0, 0.0, rect.width().max(1.0), rect.height().max(1.0))
            } else {
                rect
            };
            let output = unbound_widgets::emit_canvas_tile_layer_in_layer(
                emit_bounds,
                &resolved,
                draw_z,
                *clip,
                *pass_layer,
                *chunk_id,
            );
            if !output.primitives.is_empty() {
                push_resolved_widget_output(
                    &mut self.collector,
                    entry.key,
                    output,
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    &mut self.icon_motions,
                    self.ctx.motion_policy,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
        }
    }
}
