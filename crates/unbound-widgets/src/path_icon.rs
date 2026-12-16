//! 矢量路径图标（`PathIcon`）。
//!
//! 对齐 WinUI 3 `PathIcon`：通过统一图标渲染管线发射 [`IconDrawCommand`]，
//! 支持自定义 [`PathIconSource`] 与确定性默认矢量路径，在 24 态下保持恒定图元与图标指令数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{IconRenderOptions, IconSource, PathIconSource};
use unbound_input::{HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::surface;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 图标槽位圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ICON_RADIUS: f32 = 4.0;
/// 默认对等展示用 24×24 视口 SVG 菱形与星芒矢量路径数据。
const DEFAULT_PATH_DATA: &str = "M12 2L22 12L12 22L2 12ZM12 7L15 12L12 17L9 12Z";
/// 默认矢量路径描边线宽（规范 24×24 视口坐标系）。
const DEFAULT_PATH_STROKE_WIDTH: f32 = 1.75;

/// 矢量路径图标描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct PathIconDesc {
    /// 图标外框矩形。
    pub rect: Rect,
    /// 可选自定义 SVG 路径源（供统一图标渲染管线消费）。
    pub source: Option<PathIconSource>,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl PathIconDesc {
    /// 创建矢量路径图标描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            source: None,
            z: 100.0,
        }
    }

    /// 从统一图标源 [`PathIconSource`] 创建矢量路径图标描述符。
    #[must_use]
    pub fn from_source(rect: Rect, source: PathIconSource) -> Self {
        Self {
            rect,
            source: Some(source),
            z: 100.0,
        }
    }

    /// 设置自定义 SVG 路径源。
    #[must_use]
    pub fn with_source(mut self, source: PathIconSource) -> Self {
        self.source = Some(source);
        self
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

/// 构造默认对等展示用 [`PathIconSource`]。
fn default_path_source() -> PathIconSource {
    PathIconSource::new(DEFAULT_PATH_DATA, Rect::new(0.0, 0.0, 24.0, 24.0))
        .with_stroke(DEFAULT_PATH_STROKE_WIDTH)
}

/// 发射矢量路径图标图元与延迟图标绘制指令。
#[must_use]
pub fn emit_path_icon(node: u64, desc: &PathIconDesc, state: ControlState) -> WidgetOutput {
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
    let fg = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected {
        Token::PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let optical_size = (desc.rect.width().min(desc.rect.height()) * 0.75).max(1.0);
    let path_source = desc.source.clone().unwrap_or_else(default_path_source);
    let opts = IconRenderOptions::new(fg)
        .with_disabled(disabled)
        .with_z(base_z.saturating_add(1));

    let primitives = vec![
        surface(desc.rect, ICON_RADIUS, bg, base_z),
    ];
    let icons = vec![IconDrawCommand::centered(
        IconSource::Path(path_source),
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
        a11y: Some(A11yNode::new(Role::Image, "PathIcon", desc.rect).disabled(disabled)),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::standard(desc.rect, ICON_RADIUS)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_icons::{IconAtlas, IconSource, PathIconSource};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::icon_renderer::IconEmitContext;
    use crate::path_icon::{PathIconDesc, emit_path_icon};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn emits_path_icon_command_and_resolves_to_gpu_primitive() {
        let custom = PathIconSource::new("M4 12L20 12M12 4L12 20", Rect::new(0.0, 0.0, 24.0, 24.0))
            .with_stroke(2.0);
        let desc = PathIconDesc::from_source(Rect::new(0.0, 0.0, 32.0, 32.0), custom.clone());
        let mut output = emit_path_icon(1, &desc, ControlState::default());

        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.icons.len(), 1);
        let cmd = &output.icons[0];
        assert_eq!(cmd.source, IconSource::Path(custom));
        assert_eq!(cmd.options.size, Some(24.0));
        assert!(!cmd.options.disabled);
        assert_eq!(cmd.options.color, Token::TEXT_PRIMARY);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut ctx = IconEmitContext::new(&mut atlas, 1.5);
        ctx.resolve_widget_output(&mut output, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
        assert!(output.icons.is_empty());
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(output.payloads.len(), 1);
    }

    #[test]
    fn disabled_and_default_parity_counts_are_constant_across_24_states() {
        let desc = PathIconDesc::default_parity(Rect::new(0.0, 0.0, 32.0, 32.0));
        let mut raw_prim_counts = Vec::with_capacity(24);
        let mut icon_counts = Vec::with_capacity(24);
        let mut resolved_prim_counts = Vec::with_capacity(24);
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
                        let mut out = emit_path_icon(1, &desc, state);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        if disabled {
                            assert_eq!(out.icons[0].options.color, Token::TEXT_DISABLED);
                        }
                        raw_prim_counts.push(out.primitives.len());
                        icon_counts.push(out.icons.len());

                        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
                        ctx.resolve_widget_output(&mut out, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
                        resolved_prim_counts.push(out.primitives.len());
                    }
                }
            }
        }
        assert_eq!(raw_prim_counts.len(), 24);
        assert!(raw_prim_counts.windows(2).all(|w| w[0] == w[1]), "{raw_prim_counts:?}");
        assert!(icon_counts.windows(2).all(|w| w[0] == w[1]), "{icon_counts:?}");
        assert!(
            resolved_prim_counts.windows(2).all(|w| w[0] == w[1]),
            "{resolved_prim_counts:?}"
        );
    }
}
