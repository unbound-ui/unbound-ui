//! 位图图标（`BitmapIcon`）。
//!
//! 对齐 WinUI 3 `BitmapIcon`：通过统一图标渲染管线发射 [`IconDrawCommand`]，
//! 支持单色 Alpha Mask（`monochrome: true`）与原彩光栅（`monochrome: false`）双路径，
//! 在 24 态下保持恒定图元与图标指令数。

use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{BitmapIconSource, IconImageData, IconRenderOptions, IconSource};
use unbound_input::{HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::surface;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 图标槽位圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ICON_RADIUS: f32 = 4.0;
/// 默认内联 4×4 RGBA8 栅格像素数据（四角透明、中心四色象限，便于区分单色遮罩与原彩模式）。
const DEFAULT_BITMAP_RGBA_4X4: [u8; 64] = [
    // 第 0 行：透明、蓝、青、透明
    0, 0, 0, 0, 32, 128, 240, 255, 16, 180, 168, 255, 0, 0, 0, 0,
    // 第 1 行：蓝、蓝、青、青
    32, 128, 240, 255, 64, 156, 255, 255, 24, 200, 148, 255, 16, 180, 168, 255,
    // 第 2 行：橙、橙、紫、紫
    240, 140, 32, 255, 255, 172, 64, 255, 164, 96, 240, 255, 136, 72, 224, 255,
    // 第 3 行：透明、橙、紫、透明
    0, 0, 0, 0, 240, 140, 32, 255, 136, 72, 224, 255, 0, 0, 0, 0,
];

/// 位图图标描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct BitmapIconDesc {
    /// 图标外框矩形。
    pub rect: Rect,
    /// 是否以单色主题前景色渲染（`ShowAsMonochrome`）。
    pub monochrome: bool,
    /// 可选真实位图数据源（供统一图标渲染管线消费）。
    pub source: Option<BitmapIconSource>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl BitmapIconDesc {
    /// 创建位图图标描述符（默认单色模式）。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            monochrome: true,
            source: None,
            z: 100.0,
        }
    }

    /// 从统一图标源 [`BitmapIconSource`] 创建位图图标描述符。
    #[must_use]
    pub fn from_source(rect: Rect, source: BitmapIconSource) -> Self {
        let monochrome = source.show_as_monochrome;
        Self {
            rect,
            monochrome,
            source: Some(source),
            z: 100.0,
        }
    }

    /// 设置单色渲染开关。
    #[must_use]
    pub fn with_monochrome(mut self, monochrome: bool) -> Self {
        self.monochrome = monochrome;
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（单色模式 `monochrome: true`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_monochrome(true)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 构造默认确定性 4×4 RGBA8 位图数据源。
fn default_bitmap_source(monochrome: bool) -> BitmapIconSource {
    BitmapIconSource {
        data: IconImageData::InlineRgba {
            width: 4,
            height: 4,
            pixels: Arc::from(DEFAULT_BITMAP_RGBA_4X4),
        },
        show_as_monochrome: monochrome,
    }
}

/// 发射位图图标图元与延迟图标绘制指令。
#[must_use]
pub fn emit_bitmap_icon(node: u64, desc: &BitmapIconDesc, state: ControlState) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let bg = if disabled {
        Token::NONE
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::HOVER
    } else {
        Token::NONE
    };
    let mono_fg = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let optical_size = (desc.rect.width().min(desc.rect.height()) * 0.75).max(1.0);
    let bitmap_source = match &desc.source {
        Some(bmp) => bmp.clone().with_monochrome(desc.monochrome),
        None => default_bitmap_source(desc.monochrome),
    };
    let opts = IconRenderOptions::new(mono_fg)
        .with_disabled(disabled)
        .with_z(base_z.saturating_add(1));

    let primitives = vec![
        surface(desc.rect, ICON_RADIUS, bg, base_z),
    ];
    let icons = vec![IconDrawCommand::centered(
        IconSource::Bitmap(bitmap_source),
        desc.rect,
        optical_size,
        opts,
    )];

    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [ICON_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(A11yNode::new(Role::Image, "BitmapIcon", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::standard(desc.rect, ICON_RADIUS)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::PrimType;
    use unbound_icons::{BitmapIconSource, IconAtlas, IconSource};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::bitmap_icon::{BitmapIconDesc, emit_bitmap_icon};
    use crate::icon_renderer::IconEmitContext;
    use crate::{ControlState, PointerPhase};

    #[test]
    fn monochrome_and_multicolor_resolve_to_distinct_raster_pipelines() {
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        let mono_desc = BitmapIconDesc::default_parity(Rect::new(0.0, 0.0, 32.0, 32.0));
        assert!(mono_desc.monochrome);
        let mut mono_out = emit_bitmap_icon(1, &mono_desc, ControlState::default());
        assert_eq!(mono_out.icons.len(), 1);
        assert_eq!(mono_out.icons[0].options.size, Some(24.0));
        assert_eq!(mono_out.icons[0].options.color, Token::TEXT_PRIMARY);
        assert!(!mono_out.icons[0].options.disabled);
        assert!(matches!(
            mono_out.icons[0].source,
            IconSource::Bitmap(BitmapIconSource {
                show_as_monochrome: true,
                ..
            })
        ));

        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
        ctx.resolve_widget_output(&mut mono_out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert!(mono_out.icons.is_empty());
        assert_eq!(mono_out.primitives.len(), 2);
        assert_eq!(mono_out.primitives[1].prim_type(), PrimType::Glyph);
        assert_eq!(
            mono_out.primitives[1].fill_token_or_uv,
            u32::from(Token::TEXT_PRIMARY.raw())
        );

        let color_desc = mono_desc.with_monochrome(false);
        let mut color_out = emit_bitmap_icon(1, &color_desc, ControlState::default());
        assert!(matches!(
            color_out.icons[0].source,
            IconSource::Bitmap(BitmapIconSource {
                show_as_monochrome: false,
                ..
            })
        ));
        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
        ctx.resolve_widget_output(&mut color_out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert_eq!(color_out.primitives.len(), 2);
        assert_eq!(color_out.primitives[1].prim_type(), PrimType::Image);
        assert_eq!(
            color_out.primitives[1].fill_token_or_uv,
            u32::from(Token::NONE.raw())
        );
    }

    #[test]
    fn custom_source_respects_desc_monochrome_override() {
        let custom = BitmapIconSource::external_texture(7, true);
        let desc = BitmapIconDesc::from_source(Rect::new(0.0, 0.0, 32.0, 32.0), custom)
            .with_monochrome(false);
        let output = emit_bitmap_icon(1, &desc, ControlState::default());
        assert_eq!(
            output.icons[0].source,
            IconSource::Bitmap(BitmapIconSource::external_texture(7, false))
        );
    }

    #[test]
    fn primitive_and_icon_counts_are_constant_across_24_states() {
        let desc = BitmapIconDesc::default_parity(Rect::new(0.0, 0.0, 32.0, 32.0));
        let mut raw_counts = Vec::with_capacity(24);
        let mut resolved_counts = Vec::with_capacity(24);
        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);

        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let state = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        let mut out = emit_bitmap_icon(1, &desc, state);
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        if disabled {
                            assert_eq!(out.icons[0].options.color, Token::TEXT_DISABLED);
                        }
                        raw_counts.push(out.primitives.len());

                        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
                        ctx.resolve_widget_output(&mut out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        resolved_counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(raw_counts.len(), 24);
        assert!(raw_counts.windows(2).all(|w| w[0] == w[1]), "{raw_counts:?}");
        assert!(
            resolved_counts.windows(2).all(|w| w[0] == w[1]),
            "{resolved_counts:?}"
        );
    }
}
