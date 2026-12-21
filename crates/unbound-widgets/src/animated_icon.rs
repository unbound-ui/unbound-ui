//! 动态矢量图标（`AnimatedIcon`）。
//!
//! 对齐 WinUI 3 `AnimatedIcon`：通过统一图标渲染管线发射 [`IconDrawCommand`]，
//! 按 [`AnimatedIconPreset`]、`progress` 与 `reduced_motion` 渲染解析曲线动态图标，
//! 在 24 态下维持恒定图元与图标指令数。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_icons::{AnimatedIconPreset, AnimatedIconSource, IconRenderOptions, IconSource};
use unbound_input::{CursorKind, HitRegion, Shape};
use unbound_anim::{LoopCycleToken, MotionCategory, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, UiWidget, WidgetTickOutcome};
use crate::icon_renderer::IconDrawCommand;
use crate::shell::icon_motion_active_loop;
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

    /// 返回当前动态图标预设是否需要持续循环动画驱动。
    #[must_use]
    pub const fn is_continuous_animation(&self) -> bool {
        self.preset.is_continuous() && !self.reduced_motion
    }
}

/// [`AnimatedIconDesc`] 在声明式控件树中的自驱循环相位状态（ADR-0107）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnimatedIconState {
    phase: f32,
}

impl AnimatedIconState {
    /// 创建归零初始状态。
    #[must_use]
    pub const fn new() -> Self {
        Self { phase: 0.0 }
    }

    /// 当前归一化循环相位 `[0.0, 1.0)`。
    #[must_use]
    pub const fn phase(&self) -> f32 {
        self.phase
    }

    /// 按时间步长 `dt`（秒）与四分类动效策略（`MotionCategory::Decorative`）推进自驱循环相位（周期 1.2s）。
    pub fn tick(&mut self, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if policy.should_snap_for(MotionCategory::Decorative, false) {
            if self.phase.abs() > f32::EPSILON {
                self.phase = 0.0;
                return WidgetTickOutcome::repaint_once();
            }
            return WidgetTickOutcome::IDLE;
        }
        let effective_dt = policy.effective_dt_for(MotionCategory::Decorative, dt);
        let changed = if effective_dt > 0.0 {
            self.phase = (self.phase + effective_dt / LoopCycleToken::Standard.secs()).rem_euclid(1.0);
            true
        } else {
            false
        };
        WidgetTickOutcome {
            repaint: changed,
            relayout: false,
            keep_animating: true,
        }
    }
}

impl UiWidget for AnimatedIconDesc {
    type State = AnimatedIconState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(24.0), self.rect.height().max(24.0))
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if !self.is_continuous_animation() {
            return WidgetTickOutcome::IDLE;
        }
        state.tick(dt, policy)
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.is_continuous_animation()
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if self.is_continuous_animation() {
            desc.progress = (self.progress + state.phase).rem_euclid(1.0);
        }
        emit_animated_icon(node, &desc, control)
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
    let mut icon_cmd = IconDrawCommand::centered(
        IconSource::Animated(anim_source),
        desc.rect,
        optical_size,
        opts,
    );
    if matches!(
        desc.preset,
        AnimatedIconPreset::Spinner
            | AnimatedIconPreset::RefreshSpin
            | AnimatedIconPreset::SyncSpin
            | AnimatedIconPreset::Pulse
    ) {
        icon_cmd = icon_cmd.with_motion_slot(icon_motion_active_loop(0, None, disabled));
    }
    let icons = vec![icon_cmd];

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
        ctx.resolve_widget_output(&mut output, &mut vec![unbound_gpu::data::GpuTransform::IDENTITY]);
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

#[cfg(test)]
mod tick_protocol_tests {
    use unbound_anim::MotionPolicy;
    use unbound_icons::AnimatedIconPreset;
    use unbound_math::Rect;

    use crate::animated_icon::AnimatedIconDesc;
    use crate::ergonomics::{UiWidget, WidgetTickOutcome};

    #[test]
    fn continuous_animated_icon_ticks_and_stops_on_reduced_motion() {
        let desc = AnimatedIconDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0))
            .with_preset(AnimatedIconPreset::SyncSpin);
        assert!(desc.is_continuous_animation());

        let mut state = desc.initial_state();
        let outcome = desc.tick(&mut state, 0.3, MotionPolicy::normal());
        assert!(outcome.repaint);
        assert!(outcome.keep_animating);
        assert!(state.phase() > 0.2);

        let reduced = desc.tick(&mut state, 0.3, MotionPolicy::reduced());
        assert!(reduced.repaint);
        assert!(!reduced.keep_animating);
        assert_eq!(state.phase(), 0.0);
    }

    #[test]
    fn transition_animated_icon_is_idle_on_tick() {
        let desc = AnimatedIconDesc::new(Rect::new(0.0, 0.0, 32.0, 32.0))
            .with_preset(AnimatedIconPreset::MenuToBack);
        assert!(!desc.is_continuous_animation());

        let mut state = desc.initial_state();
        let outcome = desc.tick(&mut state, 0.3, MotionPolicy::normal());
        assert_eq!(outcome, WidgetTickOutcome::IDLE);
    }
}
