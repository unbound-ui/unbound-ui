//! 程序化表面、容器背板、亚克力模糊、框选叠加层与纯命中区域的延迟发射逻辑。

use super::EmitCtx;
use crate::AppRuntime;
use crate::Application;
use crate::PendingWidget;
use crate::WidgetSpec;
use crate::push_resolved_widget_output;
use unbound_abi::PORTAL_Z_BASE;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_gpu::data::PrimType;
use unbound_gpu::data::SubElement;
use unbound_input::CursorKind;
use unbound_theme::ThemeKind;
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
        desc.z = entry.z_base.saturating_add(desc.z);
        let out = unbound_widgets::emit_procedural_grid(&desc);
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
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
        desc.z = entry.z_base.saturating_add(desc.z);
        let out = unbound_widgets::emit_gradient_surface(&desc);
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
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
        desc.z = entry.z_base.saturating_add(desc.z);
        let out = unbound_widgets::emit_checkerboard(&desc);
        push_resolved_widget_output(
            &mut self.collector,
            entry.key,
            out,
            &mut self.icon_atlas,
            &mut text_ctx,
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
            z,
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
        if rect.width() > 0.0 && rect.height() > 0.0 {
            let mut primitives = Vec::with_capacity(2);
            let clamped_opacity = opacity.clamp(0.0, 1.0);
            if *shadow_blur > 0.0 {
                let mut shadow = unbound_widgets::primitive::instance(
                    rect,
                    *radii,
                    unbound_theme::Token::NONE,
                    unbound_theme::Token::NONE,
                    0.0,
                    *shadow_blur,
                    PrimType::Shadow,
                    SubElement::Shadow,
                    *z,
                );
                shadow.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(*z, clamped_opacity);
                primitives.push(shadow);
            }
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
            if fill.is_visible() || eff_border_width > 0.0 {
                let border_only = !fill.is_visible() && eff_border_width > 0.0;
                let (prim_type, sub_elem) = if border_only {
                    (PrimType::Stroke, SubElement::Border)
                } else {
                    (PrimType::RoundedRect, SubElement::Background)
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
                    0.0,
                    prim_type,
                    sub_elem,
                    *z,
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
                surface.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(*z, clamped_opacity);
                primitives.push(surface);
            }
            let hit = if *hit_scrim {
                Some(unbound_input::HitRegion::new(
                    entry.key,
                    2,
                    u32::from(*z),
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
            z,
        } = &entry.spec
        else {
            return;
        };
        let rect = ctx.rect;
        let eff_width = width.max(0.0);
        if rect.width() <= 0.0 || rect.height() <= 0.0 || eff_width <= 0.0 || !color.is_visible() {
            return;
        }
        let expand = *offset + eff_width;
        let expanded_rect = unbound_math::Rect::new(
            rect.origin.x - expand,
            rect.origin.y - expand,
            (rect.width() + expand * 2.0).max(0.0),
            (rect.height() + expand * 2.0).max(0.0),
        );
        if expanded_rect.width() <= 0.0 || expanded_rect.height() <= 0.0 {
            return;
        }
        let outer_radii = radii.map(|r| if r > 0.0 { (r + expand).max(0.0) } else { 0.0 });
        let mut extra_flags = unbound_gpu::PrimFlags::EMPTY;
        let (border_word, border_tok) = match *color {
            unbound_abi::FillColor::Token(tok) => (u32::from(tok), unbound_theme::Token::new(tok)),
            unbound_abi::FillColor::Rgba(rgba) => {
                extra_flags = extra_flags | unbound_gpu::PrimFlags::DIRECT_RGBA_BORDER;
                (unbound_gpu::pack_rgba8(rgba), unbound_theme::Token::NONE)
            }
        };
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
            *z,
        );
        stroke.fill_token_or_uv = 0;
        stroke.border_token_or_tex = border_word;
        stroke.set_border_width(eff_width);
        if extra_flags != unbound_gpu::PrimFlags::EMPTY {
            stroke.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
                PrimType::Stroke,
                unbound_gpu::BlendMode::Normal,
                unbound_gpu::PrimFlags::with_sub(SubElement::Border, extra_flags).bits(),
            );
        }
        stroke.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(*z, clamped_opacity);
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
            raster_scale,
            self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
        );
    }

    /// 注册可交互容器的纯命中区域。
    #[inline(never)]
    pub(super) fn emit_interactive_hit(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::InteractiveHit {
            z,
            cursor,
            receive_ancestor_hover,
            block_ancestor_hover,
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
            let hit = Some(
                if i32::from(entry.z_base) >= PORTAL_Z_BASE {
                    unbound_input::HitRegion::new(entry.key, 2, u32::from(*z), rect)
                        .with_cursor(*cursor)
                } else {
                    unbound_input::HitRegion::ui(entry.key, u32::from(*z), rect)
                        .with_cursor(*cursor)
                }
                .with_ancestor_hover(*receive_ancestor_hover)
                .with_block_ancestor_hover(*block_ancestor_hover),
            );
            push_resolved_widget_output(
                &mut self.collector,
                entry.key,
                WidgetOutput {
                    hit,
                    ..Default::default()
                },
                &mut self.icon_atlas,
                &mut text_ctx,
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
            f32::from(entry.z_base.saturating_add(745)),
        );
    }

    /// 发射应用内亚克力浮层背板并提交 GPU 模糊请求。
    #[inline(never)]
    pub(super) fn emit_acrylic_backdrop(&mut self, entry: &PendingWidget, ctx: EmitCtx) {
        let WidgetSpec::AcrylicBackdrop { preset, radius } = &entry.spec else {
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
        if !rect.is_empty() {
            // 在浮岛基准深度 `entry.z_base` 发射不透明命中区（严格高于底层舞台且低于浮岛子控件），
            // 阻止留白/内边距区域的悬停光标与点击事件穿透到底层内容。
            let hit = Some(
                if i32::from(entry.z_base) >= PORTAL_Z_BASE {
                    unbound_input::HitRegion::new(
                        entry.key,
                        unbound_input::PORTAL_LAYER,
                        u32::from(entry.z_base),
                        rect,
                    )
                } else {
                    unbound_input::HitRegion::ui(entry.key, u32::from(entry.z_base), rect)
                }
                .with_shape(unbound_input::Shape::Rounded {
                    radii: [*radius; 4],
                })
                .with_cursor(CursorKind::Default)
                .with_block_ancestor_hover(true),
            );
            if matches!(self.ctx.theme, ThemeKind::HighContrast)
                || matches!(preset, unbound_theme::AcrylicPreset::Solid)
            {
                let fallback = unbound_widgets::primitive::surface(
                    rect,
                    *radius,
                    unbound_theme::Token::ACRYLIC_FALLBACK,
                    entry.z_base,
                );
                push_resolved_widget_output(
                    &mut self.collector,
                    entry.key,
                    unbound_widgets::WidgetOutput {
                        primitives: vec![fallback],
                        hit,
                        ..Default::default()
                    },
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            } else {
                if let Some(bd) =
                    unbound_widgets::BackdropRequest::acrylic(entry.key, rect, *preset)
                {
                    self.collector
                        .backdrops
                        .push(bd.with_corner_radius(*radius).with_z(entry.z_base));
                }
                push_resolved_widget_output(
                    &mut self.collector,
                    entry.key,
                    unbound_widgets::WidgetOutput {
                        hit,
                        ..Default::default()
                    },
                    &mut self.icon_atlas,
                    &mut text_ctx,
                    raster_scale,
                    self.ctx.theme == unbound_theme::ThemeKind::HighContrast,
                );
            }
        }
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
        chrome.z = entry.z_base;
        if chrome.node == 0 {
            chrome.node = entry.key;
        }
        self.collector.push(
            entry.key,
            unbound_widgets::WidgetOutput::default().with_surface(chrome),
        );
    }
}
