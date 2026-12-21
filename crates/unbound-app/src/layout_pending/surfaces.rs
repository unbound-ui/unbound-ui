//! 程序化表面、容器背板、亚克力模糊、框选叠加层与纯命中区域的延迟发射逻辑。

use super::EmitCtx;
use super::ZResolver;
use crate::AppRuntime;
use crate::Application;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::PrimType;
use unbound_gpu::data::SubElement;
use unbound_input::CursorKind;
use unbound_widgets::WidgetOutput;

impl<A: Application> AppRuntime<A> {
    /// 发射单图元程序化 SDF 网格表面。
    #[inline(never)]
    pub(super) fn emit_procedural_grid(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::ProceduralGrid(desc) = &entry.spec else {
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
        let mut desc = *desc;
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        if desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            return;
        }
        desc.z = ZResolver::resolve_leaf(entry.z_base, entry.depth_z, desc.z);
        let out = unbound_widgets::emit_procedural_grid(&desc);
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

    /// 发射四向自定义双色 GPU 渐变表面。
    #[inline(never)]
    pub(super) fn emit_gradient_surface(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::GradientSurface(desc) = &entry.spec else {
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
        let mut desc = *desc;
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        if desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            return;
        }
        desc.z = ZResolver::resolve_leaf(entry.z_base, entry.depth_z, desc.z);
        let out = unbound_widgets::emit_gradient_surface(&desc);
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

    /// 发射程序化棋盘格表面。
    #[inline(never)]
    pub(super) fn emit_checkerboard(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::Checkerboard(desc) = &entry.spec else {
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
        let mut desc = *desc;
        if rect.width() > 0.0 && rect.height() > 0.0 {
            desc.rect = rect;
        }
        if desc.rect.width() <= 0.0 || desc.rect.height() <= 0.0 {
            return;
        }
        desc.z = ZResolver::resolve_leaf(entry.z_base, entry.depth_z, desc.z);
        let out = unbound_widgets::emit_checkerboard(&desc);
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

    /// 发射容器背景、边框、阴影与可选拦截遮罩图元。
    #[inline(never)]
    pub(super) fn emit_box_surface(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::BoxSurface {
            fill,
            border,
            border_width,
            radii,
            shadow_blur,
            opacity,
            local_z_offset,
            hit_scrim,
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
        let z = ZResolver::resolve_container_element(entry.z_base, *local_z_offset);
        if rect.width() > 0.0 && rect.height() > 0.0 {
            let mut primitives = Vec::with_capacity(2);
            let clamped_opacity = opacity.clamp(0.0, 1.0);
            let clamped_shadow_blur = shadow_blur.max(0.0);
            let mut extra_flags = unbound_gpu::PrimFlags::EMPTY;
            let (fill_word, fill_tok) = match *fill {
                unbound_abi::FillColor::Token(tok) => {
                    (u32::from(tok), unbound_theme::Token::new(tok))
                }
                unbound_abi::FillColor::Rgba(rgba) => {
                    extra_flags = extra_flags | unbound_gpu::PrimFlags::DIRECT_RGBA_FILL;
                    (unbound_gpu::pack_rgba8(rgba), unbound_theme::Token::NONE)
                }
            };
            let (border_word, border_tok, eff_border_width) = match *border {
                unbound_abi::FillColor::Token(tok) => {
                    let t = unbound_theme::Token::new(tok);
                    let bw = if t == unbound_theme::Token::NONE {
                        0.0
                    } else {
                        border_width.max(0.0)
                    };
                    (u32::from(tok), t, bw)
                }
                unbound_abi::FillColor::Rgba(rgba) => {
                    extra_flags = extra_flags | unbound_gpu::PrimFlags::DIRECT_RGBA_BORDER;
                    let bw = if rgba[3] == 0 {
                        0.0
                    } else {
                        border_width.max(0.0)
                    };
                    (
                        unbound_gpu::pack_rgba8(rgba),
                        unbound_theme::Token::NONE,
                        bw,
                    )
                }
            };
            let has_visible_surface = fill.is_visible() || eff_border_width > 0.0;
            let border_only = !fill.is_visible() && eff_border_width > 0.0;
            // 收敛至与 `SurfaceChrome` 一致的 `PrimType::RoundedRect` 解析阴影：
            // 常规填充表面直接通过 `shadow_blur` 字段承载阴影；仅边框或纯阴影容器以透明 `RoundedRect` 承载。
            if clamped_shadow_blur > 0.0 && (!has_visible_surface || border_only) {
                let mut shadow = unbound_widgets::primitive::instance(
                    rect,
                    *radii,
                    unbound_theme::Token::NONE,
                    unbound_theme::Token::NONE,
                    0.0,
                    clamped_shadow_blur,
                    PrimType::RoundedRect,
                    SubElement::Shadow,
                    z,
                );
                shadow.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
                primitives.push(shadow);
            }
            if has_visible_surface {
                let (prim_type, sub_elem) = if border_only {
                    (PrimType::Stroke, SubElement::Border)
                } else {
                    (PrimType::RoundedRect, SubElement::Background)
                };
                let surface_shadow = if border_only {
                    0.0
                } else {
                    clamped_shadow_blur
                };
                let mut surface = unbound_widgets::primitive::instance(
                    rect,
                    *radii,
                    if border_only {
                        unbound_theme::Token::NONE
                    } else {
                        fill_tok
                    },
                    border_tok,
                    eff_border_width,
                    surface_shadow,
                    prim_type,
                    sub_elem,
                    z,
                );
                surface.fill_token_or_uv = if border_only { 0 } else { fill_word };
                surface.border_token_or_tex = border_word;
                surface.set_border_width(eff_border_width);
                if extra_flags != unbound_gpu::PrimFlags::EMPTY {
                    surface.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                        prim_type,
                        unbound_gpu::BlendMode::Normal,
                        unbound_gpu::PrimFlags::with_sub(sub_elem, extra_flags).bits(),
                    );
                }
                surface.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
                primitives.push(surface);
            }
            let hit = if *hit_scrim {
                Some(unbound_input::HitRegion::new(
                    entry.key,
                    unbound_input::HitLayer::from_z(z),
                    u32::from(z),
                    rect,
                ))
            } else {
                None
            };
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                WidgetOutput {
                    primitives,
                    hit,
                    ..Default::default()
                },
                &mut self.icon_atlas,
                &mut text_ctx,
                &mut self.icon_motions,
                self.ctx.motion_policy,
                raster_scale,
                self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
            );
        }
    }

    /// Emits a layout-independent outset outline stroke primitive with concentric corner radii.
    #[inline(never)]
    pub(super) fn emit_box_outline(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::BoxOutline {
            color,
            width,
            offset,
            radii,
            opacity,
            local_z_offset,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let eff_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        if rect.width() <= 0.0 || rect.height() <= 0.0 || eff_width <= 0.0 || !color.is_visible() {
            return;
        }
        let eff_offset = if offset.is_finite() {
            offset.max(0.0)
        } else {
            0.0
        };
        let expand = eff_offset + eff_width;
        let expanded_rect = unbound_math::Rect::new(
            rect.origin.x - expand,
            rect.origin.y - expand,
            (rect.width() + expand * 2.0).max(0.0),
            (rect.height() + expand * 2.0).max(0.0),
        );
        if expanded_rect.width() <= 0.0 || expanded_rect.height() <= 0.0 {
            return;
        }
        // 按当前 CornerContext 结算同心外扩圆角（直角模式/内圆角 0.0 归零，保留超椭圆曲率 n），
        // 并置位 CORNER_EXEMPT 防止 SceneCollector::apply_corner_to_primitive 对结果二次缩放。
        let (outer_radii, effective_n) = unbound_widgets::resolve_concentric_outset_radii(
            *radii,
            expand,
            self.collector.corner_context(),
        );
        let mut extra_flags = unbound_gpu::PrimFlags::CORNER_EXEMPT;
        let (border_word, border_tok) = match *color {
            unbound_abi::FillColor::Token(tok) => (u32::from(tok), unbound_theme::Token::new(tok)),
            unbound_abi::FillColor::Rgba(rgba) => {
                extra_flags = extra_flags | unbound_gpu::PrimFlags::DIRECT_RGBA_BORDER;
                (unbound_gpu::pack_rgba8(rgba), unbound_theme::Token::NONE)
            }
        };
        let z = ZResolver::resolve_container_element(entry.z_base, *local_z_offset);
        let clamped_opacity = opacity.clamp(0.0, 1.0);
        let mut stroke = unbound_widgets::primitive::instance(
            expanded_rect,
            outer_radii,
            unbound_theme::Token::NONE,
            border_tok,
            eff_width,
            0.0,
            PrimType::Stroke,
            SubElement::Border,
            z,
        );
        stroke.fill_token_or_uv = 0;
        stroke.border_token_or_tex = border_word;
        stroke.set_border_width(eff_width);
        stroke.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
            PrimType::Stroke,
            unbound_gpu::BlendMode::Normal,
            unbound_gpu::PrimFlags::with_sub(SubElement::Border, extra_flags).bits(),
        );
        stroke.set_corner_n(effective_n);
        stroke.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z, clamped_opacity);
        let raster_scale = ctx.raster_scale;
        let mut text_ctx = unbound_widgets::TextCtx {
            engine: &mut self.text_engine,
            cache: &mut self.glyph_cache,
            atlas_clock: self.frame_count,
            raster_scale,
            caret_blink_visible: true,
        };
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            WidgetOutput {
                primitives: vec![stroke],
                ..Default::default()
            },
            &mut self.icon_atlas,
            &mut text_ctx,
            &mut self.icon_motions,
            self.ctx.motion_policy,
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 注册可交互容器的纯命中区域。
    #[inline(never)]
    pub(super) fn emit_interactive_hit(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::InteractiveHit {
            local_z_offset,
            cursor,
            receive_ancestor_hover,
            block_ancestor_hover,
            focusable,
            focus_radius,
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
        if rect.width() > 0.0 && rect.height() > 0.0 {
            let z = ZResolver::resolve_container_element(entry.z_base, *local_z_offset);
            let hit = Some(
                if ZResolver::is_portal(entry.z_base) {
                    unbound_input::HitRegion::new(
                        entry.key,
                        unbound_input::HitLayer::from_z(entry.z_base),
                        u32::from(z),
                        rect,
                    )
                    .with_cursor(*cursor)
                } else {
                    unbound_input::HitRegion::ui(entry.key, u32::from(z), rect).with_cursor(*cursor)
                }
                .with_ancestor_hover(*receive_ancestor_hover)
                .with_block_ancestor_hover(*block_ancestor_hover),
            );
            let mut output = WidgetOutput {
                hit,
                ..Default::default()
            };
            if *focusable {
                self.focusable_containers.insert(entry.key);
                output.focusable = true;
                if ctx.state.focus_visible {
                    output.focus_visual = Some(unbound_widgets::FocusVisualSpec::standard(
                        rect,
                        *focus_radius,
                    ));
                }
            }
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

    /// 发射标准 Fluent 橡皮筋框选叠加层。
    #[inline(never)]
    pub(super) fn emit_marquee_overlay(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::MarqueeOverlay { marquee_rect } = &entry.spec else {
            return;
        };
        let rect = ctx.rect;
        let accent = unbound_theme::ThemeSet::for_product_with_system_accent(
            self.ctx.preset,
            self.ctx.accent,
            self.ctx.resolved_system_accent(),
        )
        .palette(self.ctx.theme)
        .color(unbound_theme::Token::ACCENT);
        self.collector.push_marquee_overlay(
            entry.key,
            *marquee_rect,
            rect,
            accent,
            f32::from(ZResolver::resolve_marquee(entry.z_base)),
        );
    }

    pub(super) fn emit_surface_chrome(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::SurfaceChrome(template) = &entry.spec else {
            return;
        };
        let EmitCtx { rect, .. } = ctx;
        if rect.is_empty() {
            return;
        }
        let mut chrome = *template;
        chrome.rect = rect;
        chrome.z =
            ZResolver::resolve_surface_chrome(entry.z_base, entry.depth_z, chrome.role, chrome.z);
        if chrome.node == 0 {
            chrome.node = entry.key;
        }
        let mut out = unbound_widgets::WidgetOutput::default().with_surface(chrome);
        if matches!(
            chrome.role,
            unbound_widgets::SurfaceRole::Overlay | unbound_widgets::SurfaceRole::Dialog
        ) && ZResolver::is_portal(entry.z_base)
        {
            out.hit = Some(
                unbound_input::HitRegion::new(
                    entry.key,
                    unbound_input::HitLayer::from_z(entry.z_base),
                    u32::from(ZResolver::resolve_container_element(entry.z_base, 1)),
                    rect,
                )
                .with_shape(unbound_input::Shape::Rounded {
                    radii: chrome.corner_radii,
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Default)
                .with_block_ancestor_hover(true),
            );
        }
        self.collector.push(entry.key, out);
    }
}
