//! 全彩图像图标（`ImageIcon`）。
//!
//! 对齐 WinUI 3 `ImageIcon`：保留外框、焦点环、命中区与 A11y，并通过统一图标渲染管线
//! 发射 [`IconDrawCommand`] 渲染真实全彩 RGBA 图像，在 24 态下保持恒定图元与图标指令数。

use std::sync::Arc;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{
    IconImageData, IconObjectFit, IconRenderOptions, IconSource, ImageIconSource,
};
use unbound_input::{HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::outlined;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 图标外框圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ICON_RADIUS: f32 = 4.0;
/// 默认内联 4×4 全彩 RGBA8 图像像素数据（天蓝底、暖阳与山峦配色，始终走原彩管线）。
const DEFAULT_IMAGE_RGBA_4X4: [u8; 64] = [
    // 第 0 行：暖黄太阳 + 天空蓝
    255, 208, 64, 255, 110, 188, 250, 255, 92, 174, 246, 255, 78, 162, 242, 255,
    // 第 1 行：天空蓝 + 云白
    110, 188, 250, 255, 236, 246, 255, 255, 110, 188, 250, 255, 92, 174, 246, 255,
    // 第 2 行：浅绿山坡 + 靛蓝远山
    64, 178, 116, 255, 48, 162, 102, 255, 62, 112, 214, 255, 52, 98, 198, 255,
    // 第 3 行：深绿前景 + 靛蓝山脚
    36, 136, 86, 255, 48, 152, 96, 255, 42, 86, 182, 255, 34, 72, 164, 255,
];

/// 全彩图像图标描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct ImageIconDesc {
    /// 图标外框矩形。
    pub rect: Rect,
    /// 可选全彩图像数据源（供统一图标渲染管线消费）。
    pub source: Option<ImageIconSource>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl ImageIconDesc {
    /// 创建全彩图像图标描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            source: None,
            z: 100.0,
        }
    }

    /// 从统一图标源 [`ImageIconSource`] 创建全彩图像图标描述符。
    #[must_use]
    pub fn from_source(rect: Rect, source: ImageIconSource) -> Self {
        Self {
            rect,
            source: Some(source),
            z: 100.0,
        }
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 构造默认确定性 4×4 全彩 RGBA8 图像数据源。
fn default_image_source() -> ImageIconSource {
    ImageIconSource {
        data: IconImageData::InlineRgba {
            width: 4,
            height: 4,
            pixels: Arc::from(DEFAULT_IMAGE_RGBA_4X4),
        },
        fit: IconObjectFit::Contain,
    }
}

/// 发射全彩图像图标图元与延迟图标绘制指令。
#[must_use]
pub fn emit_image_icon(node: u64, desc: &ImageIconDesc, state: ControlState) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let frame_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if state.selected {
        Token::PRIMARY_SOFT
    } else if pressed {
        Token::PRESSED
    } else if hovered {
        Token::CONTROL_HOVER
    } else {
        Token::CARD_BG
    };
    let frame_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let fg = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let side = desc.rect.width().min(desc.rect.height()).max(0.0);
    let frame_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - side) * 0.5,
        desc.rect.origin.y + (desc.rect.height() - side) * 0.5,
        side,
        side,
    );

    let inset = (side * 0.14).max(2.0);
    let inner_side = (side - inset * 2.0).max(1.0);
    let inner_rect = Rect::new(
        frame_rect.origin.x + (side - inner_side) * 0.5,
        frame_rect.origin.y + (side - inner_side) * 0.5,
        inner_side,
        inner_side,
    );

    let image_source = desc.source.clone().unwrap_or_else(default_image_source);
    let opts = IconRenderOptions::new(fg)
        .with_disabled(disabled)
        .with_z(base_z.saturating_add(1));

    let primitives = vec![
        outlined(
            frame_rect,
            ICON_RADIUS,
            frame_bg,
            frame_border,
            1.0,
            0.0,
            base_z,
        ),
    ];
    let icons = vec![IconDrawCommand::centered(
        IconSource::Image(image_source),
        inner_rect,
        inner_side,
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
        a11y: Some(A11yNode::new(Role::Image, "ImageIcon", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::standard(desc.rect, ICON_RADIUS)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_gpu::data::PrimType;
    use unbound_icons::{IconAtlas, IconSource, ImageIconSource};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::icon_renderer::IconEmitContext;
    use crate::image_icon::{ImageIconDesc, emit_image_icon};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn emits_full_color_image_icon_command_and_resolves_to_image_primitive() {
        let custom = ImageIconSource::external_texture(9);
        let desc = ImageIconDesc::from_source(Rect::new(0.0, 0.0, 32.0, 32.0), custom.clone());
        let mut output = emit_image_icon(1, &desc, ControlState::default());

        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.icons.len(), 1);
        let cmd = &output.icons[0];
        assert_eq!(cmd.source, IconSource::Image(custom));
        assert!(cmd.options.size.is_some());
        assert!(!cmd.options.disabled);
        assert_eq!(cmd.options.color, Token::TEXT_PRIMARY);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
        ctx.resolve_widget_output(&mut output, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert!(output.icons.is_empty());
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(output.primitives[1].prim_type(), PrimType::Image);
        assert_eq!(output.primitives[1].border_token_or_tex, 9);
    }

    #[test]
    fn default_parity_resolves_and_keeps_counts_constant_across_24_states() {
        let desc = ImageIconDesc::default_parity(Rect::new(0.0, 0.0, 32.0, 32.0));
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
                        let mut out = emit_image_icon(1, &desc, state);
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        if disabled {
                            assert_eq!(out.icons[0].options.color, Token::TEXT_DISABLED);
                        }
                        raw_counts.push(out.primitives.len());

                        let mut ctx = IconEmitContext::new(&mut atlas, 1.25);
                        ctx.resolve_widget_output(&mut out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        assert_eq!(out.primitives[1].prim_type(), PrimType::Image);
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
