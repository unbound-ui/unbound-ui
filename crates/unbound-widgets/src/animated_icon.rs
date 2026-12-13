//! 动态矢量图标（`AnimatedIcon`）。
//!
//! 对齐 WinUI 3 `AnimatedIcon`：通过统一图标渲染管线发射 [`IconDrawCommand`]，
//! 按 [`AnimatedIconPreset`]、`progress` 与 `reduced_motion` 渲染解析曲线动态图标，
//! 在 24 态下维持恒定图元与图标指令数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_math::Rect;
use unbound_theme::Token;

use crate::icon_renderer::IconDrawCommand;
use crate::primitive::outlined;
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 图标容器圆角半径（对齐 WinUI `ControlCornerRadius = 4.0`）。
const ICON_RADIUS: f32 = 4.0;

/// 动态矢量图标描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedIconDesc {
    /// 图标外框矩形。
    pub rect: Rect,
    /// 动画预设种类。
    pub preset: AnimatedIconPreset,
    /// 关键帧插值进度（`0.0..=1.0`）。
    pub progress: f32,
    /// 是否遵守系统减少动态效果（降级为静态关键帧）。
    pub reduced_motion: bool,
    /// 基础绘制顺序键。
    pub z: f32,
}

impl AnimatedIconDesc {
    /// 创建动态矢量图标描述符。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            preset: AnimatedIconPreset::MenuToBack,
            progress: 0.0,
            reduced_motion: false,
            z: 100.0,
        }
    }

    /// 从统一图标源 [`AnimatedIconSource`] 创建动态图标描述符。
    #[must_use]
    pub fn from_source(rect: Rect, source: AnimatedIconSource) -> Self {
        Self {
            rect,
            preset: source.preset,
            progress: source.progress.clamp(0.0, 1.0),
            reduced_motion: source.reduced_motion,
            z: 100.0,
        }
    }

    /// 设置动画预设种类。
    #[must_use]
    pub const fn with_preset(mut self, preset: AnimatedIconPreset) -> Self {
        self.preset = preset;
        self
    }

    /// 设置减少动态效果降级标志。
    #[must_use]
    pub const fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        self
    }

    /// 设置关键帧插值进度（自动钳制到 `0.0..=1.0`）。
    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = progress.clamp(0.0, 1.0);
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    /// 构造标准对等展示示例（静止首帧 `progress = 0.0`）。
    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect).with_progress(0.0)
    }
}

/// 将浮点深度安全钳制为 `u16`。
fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// 发射动态矢量图标容器图元与延迟图标绘制指令。
#[must_use]
pub fn emit_animated_icon(
    node: u64,
    desc: &AnimatedIconDesc,
    state: ControlState,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let stroke_color = if disabled {
        Token::TEXT_DISABLED
    } else if state.selected || pressed {
        Token::PRIMARY
    } else if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::TEXT_PRIMARY
    };

    let optical_size = (desc.rect.width().min(desc.rect.height()) * 0.75).max(1.0);
    let anim_source = AnimatedIconSource {
        preset: desc.preset,
        progress: desc.progress.clamp(0.0, 1.0),
        reduced_motion: desc.reduced_motion,
    };
    let opts = IconRenderOptions::new(stroke_color)
        .with_disabled(disabled)
        .with_reduced_motion(desc.reduced_motion)
        .with_z(base_z.saturating_add(1));

    let primitives = vec![
        outlined(
            desc.rect,
            ICON_RADIUS,
            Token::NONE,
            Token::NONE,
            0.0,
            0.0,
            base_z,
        ),
    ];
    let icons = vec![IconDrawCommand::centered(
        IconSource::Animated(anim_source),
        desc.rect,
        optical_size,
        opts,
    )];

    WidgetOutput {
        primitives,
        payloads: Vec::new(),
        icons,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect)
                .with_shape(Shape::Rounded {
                    radii: [ICON_RADIUS; 4],
                    corner_n: 2.0,
                })
                .with_cursor(CursorKind::Pointer)
        }),
        a11y: Some(
            A11yNode::new(Role::Button, "Animated icon", desc.rect)
                .clickable()
                .disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual: (state.focus_visible && !disabled)
            .then(|| crate::FocusVisualSpec::standard(desc.rect, ICON_RADIUS)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconAtlas, IconSource};
    use unbound_math::Rect;
    use unbound_theme::Token;

    use crate::animated_icon::{AnimatedIconDesc, emit_animated_icon};
    use crate::icon_renderer::IconEmitContext;
    use crate::{ControlState, PointerPhase};

    #[test]
    fn emits_animated_icon_command_and_resolves_to_curve_primitives() {
        let desc = AnimatedIconDesc::default_parity(Rect::new(0.0, 0.0, 36.0, 36.0))
            .with_preset(AnimatedIconPreset::MenuToBack)
            .with_progress(0.5);
        let mut output = emit_animated_icon(1, &desc, ControlState::default());

        assert_eq!(output.primitives.len(), 1);
        assert_eq!(output.icons.len(), 1);
        let cmd = &output.icons[0];
        assert_eq!(
            cmd.source,
            IconSource::Animated(AnimatedIconSource {
                preset: AnimatedIconPreset::MenuToBack,
                progress: 0.5,
                reduced_motion: false,
            })
        );
        assert_eq!(cmd.options.size, Some(27.0));
        assert!(!cmd.options.disabled);
        assert_eq!(cmd.options.color, Token::TEXT_PRIMARY);

        let mut atlas = IconAtlas::new();
        atlas.begin_frame(1);
        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
        ctx.resolve_widget_output(&mut output);
        assert!(output.icons.is_empty());
        assert_eq!(output.primitives.len(), 4);
        assert_eq!(output.payloads.len(), 3);
    }

    #[test]
    fn primitive_and_icon_counts_are_constant_across_24_states() {
        let desc = AnimatedIconDesc::default_parity(Rect::new(0.0, 0.0, 36.0, 36.0));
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
                        let mut out = emit_animated_icon(1, &desc, state);
                        assert_eq!(out.icons.len(), 1);
                        assert_eq!(out.icons[0].options.disabled, disabled);
                        if disabled {
                            assert_eq!(out.icons[0].options.color, Token::TEXT_DISABLED);
                        }
                        raw_counts.push(out.primitives.len());

                        let mut ctx = IconEmitContext::new(&mut atlas, 1.0);
                        ctx.resolve_widget_output(&mut out);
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
