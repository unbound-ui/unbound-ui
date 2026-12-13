//! Spinner 与 LoadingOverlay 局部加载指示器及锁定遮罩。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::GpuPrimitiveInstance;
use unbound_anim::MotionPolicy;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{TextCtx, UiWidget, WidgetTickOutcome};
use crate::primitive::{arc_stroke, surface};
use crate::{ControlState, WidgetOutput};

/// 加载环描边宽度。对齐 WinUI `ProgressRingStrokeThickness = 4`。
const SPINNER_STROKE: f32 = 4.0;
/// 旋转加载弧扫掠角度（约 108°，对齐 WinUI 3 `ProgressRing` 视觉比例）。
const SPINNER_SWEEP: f32 = core::f32::consts::TAU * 0.30;
/// 自驱旋转哨兵相位值（负值表示由框架自动推进相位，与显式 `[0.0, 1.0)` 相位零冲突且保持结构体字段向后兼容）。
const AUTO_SPIN_PHASE: f32 = -1.0;
/// 自驱旋转角速度（每 1.2 秒旋转一整圈，与 `SettingsUpdateHero` 同步旋转节拍对齐）。
pub const SPINNER_ROTATIONS_PER_SEC: f32 = 1.0 / 1.2;

/// [`Spinner`] 加载环的描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct SpinnerDesc {
    /// 边界矩形。
    pub rect: Rect,
    /// 归一化动画相位 `[0.0, 1.0]`。
    pub phase: f32,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

impl SpinnerDesc {
    /// 创建显式相位加载环描述符（`phase` 归一化到 `[0.0, 1.0)`）。
    #[must_use]
    pub fn new(rect: Rect, phase: f32) -> Self {
        Self {
            rect,
            phase: if phase.is_finite() {
                phase.rem_euclid(1.0)
            } else {
                0.0
            },
            label: "Loading".to_owned(),
            z: 750,
        }
    }

    /// 创建框架自驱旋转加载环描述符（挂载后由框架自动推进相位并保活刷新，ADR-0107）。
    #[must_use]
    pub fn spinning(rect: Rect) -> Self {
        Self {
            rect,
            phase: AUTO_SPIN_PHASE,
            label: "Loading".to_owned(),
            z: 750,
        }
    }

    /// 返回该加载环是否处于框架自驱旋转模式。
    #[must_use]
    pub const fn is_spinning(&self) -> bool {
        self.phase < 0.0
    }

    /// 设置无障碍标签。
    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// 设置基础绘制顺序键。
    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }
}

/// 自驱 [`SpinnerDesc`] 的持久化旋转相位状态（ADR-0107）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpinnerState {
    phase: f32,
}

impl SpinnerState {
    /// 创建归零初始状态。
    #[must_use]
    pub const fn new() -> Self {
        Self { phase: 0.0 }
    }

    /// 当前归一化旋转相位 `[0.0, 1.0)`。
    #[must_use]
    pub const fn phase(&self) -> f32 {
        self.phase
    }

    /// 按时间增量与动效策略推进自驱旋转相位。
    pub fn tick(&mut self, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if policy.reduced_motion {
            if self.phase.abs() > f32::EPSILON {
                self.phase = 0.0;
                return WidgetTickOutcome::repaint_once();
            }
            return WidgetTickOutcome::IDLE;
        }
        let effective_dt = (dt * policy.speed_scale.max(0.0)).max(0.0);
        let changed = if effective_dt > 0.0 {
            self.phase = (self.phase + effective_dt * SPINNER_ROTATIONS_PER_SEC).rem_euclid(1.0);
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

impl UiWidget for SpinnerDesc {
    type State = SpinnerState;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(24.0), self.rect.height().max(24.0))
    }

    fn tick(&self, state: &mut Self::State, dt: f32, policy: MotionPolicy) -> WidgetTickOutcome {
        if self.is_spinning() {
            state.tick(dt, policy)
        } else {
            WidgetTickOutcome::IDLE
        }
    }

    fn supports_tier2_direct_patch(&self) -> bool {
        self.is_spinning()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        if self.is_spinning() {
            desc.phase = state.phase();
        }
        emit_spinner(&desc, control)
    }
}

/// 覆盖任意目标矩形的 [`LoadingOverlay`] 描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingOverlayDesc {
    /// 需要遮罩的目标区域。
    pub rect: Rect,
    /// 加载是否处于激活状态。
    pub active: bool,
    /// 加载环相位 `[0.0, 1.0]`。
    pub phase: f32,
    /// 无障碍标签。
    pub label: String,
    /// 基础 z-index。
    pub z: u16,
}

/// 输出结构稳定的加载环（1 个完整轨道圆弧 + 1 个旋转扫掠圆弧 = 2 个解析圆弧图元）。
#[must_use]
pub fn emit_spinner(desc: &SpinnerDesc, state: ControlState) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2);
    let mut payloads = Vec::with_capacity(2);
    // WinUI `ProgressRing` 的 MinWidth/MinHeight = 16。
    let sz = desc.rect.width().min(desc.rect.height()).max(16.0);
    let cx = desc.rect.origin.x + desc.rect.width() * 0.5;
    let cy = desc.rect.origin.y + desc.rect.height() * 0.5;
    let stroke = SPINNER_STROKE.min(sz * 0.25);
    let radius = (sz * 0.5 - stroke * 0.5).max(2.0);

    arc_stroke(
        [cx, cy],
        radius,
        0.0,
        core::f32::consts::TAU,
        stroke,
        Token::CARD_BORDER,
        1.0,
        desc.z,
        &mut primitives,
        &mut payloads,
    );

    let effective_phase = if desc.phase.is_finite() && desc.phase >= 0.0 {
        desc.phase.rem_euclid(1.0)
    } else {
        0.0
    };
    let start_angle = effective_phase * core::f32::consts::TAU - core::f32::consts::FRAC_PI_2;
    arc_stroke(
        [cx, cy],
        radius,
        start_angle,
        SPINNER_SWEEP,
        stroke,
        if state.disabled {
            Token::DISABLED
        } else {
            Token::PRIMARY
        },
        1.0,
        desc.z + 1,
        &mut primitives,
        &mut payloads,
    );

    let a11y = A11yNode::new(Role::ProgressIndicator, desc.label.clone(), desc.rect)
        .disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

/// 输出结构稳定的加载遮罩（1 个半透明遮罩 + 2 个加载环图元 = 3 个图元）。
#[must_use]
pub fn emit_loading_overlay(desc: &LoadingOverlayDesc, state: ControlState) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(3);
    let mut scrim = surface(desc.rect, 6.0, Token::SURFACE_SUNKEN, desc.z);
    scrim.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(
        scrim.depth_u16(),
        if desc.active { 0.65 } else { 0.0 },
    );
    primitives.push(scrim);

    // 小/大两档 20/32；WinUI `ProgressRing` 的默认 Width/Height = 32。
    let spin_sz = desc.rect.width().min(desc.rect.height()).clamp(20.0, 32.0);
    let spin_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - spin_sz) * 0.5,
        desc.rect.origin.y + (desc.rect.height() - spin_sz) * 0.5,
        spin_sz,
        spin_sz,
    );
    let spin = emit_spinner(&SpinnerDesc::new(spin_rect, desc.phase), state);
    for mut p in spin.primitives {
        if !desc.active {
            p.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(p.depth_u16(), 0.0);
        }
        primitives.push(p);
    }

    let a11y = A11yNode::new(Role::ProgressIndicator, desc.label.clone(), desc.rect)
        .disabled(state.disabled);

    WidgetOutput {
        primitives,
        payloads: spin.payloads,
        hit: None,
        a11y: Some(a11y),
        focusable: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spinning_spinner_advances_phase_and_respects_reduced_motion() {
        let desc = SpinnerDesc::spinning(Rect::new(0.0, 0.0, 24.0, 24.0));
        assert!(desc.is_spinning());

        let mut state = desc.initial_state();
        assert_eq!(state.phase(), 0.0);

        let probe = desc.tick(&mut state, 0.0, MotionPolicy::default());
        assert!(probe.keep_animating);
        assert!(!probe.repaint);

        let step = desc.tick(&mut state, 0.3, MotionPolicy::default());
        assert!(step.repaint);
        assert!(!step.relayout);
        assert!(step.keep_animating);
        assert!(state.phase() > 0.2 && state.phase() < 0.3);

        let reduced = desc.tick(&mut state, 0.3, MotionPolicy::reduced());
        assert!(reduced.repaint);
        assert!(!reduced.keep_animating);
        assert_eq!(state.phase(), 0.0);

        let reduced_steady = desc.tick(&mut state, 0.3, MotionPolicy::reduced());
        assert_eq!(reduced_steady, WidgetTickOutcome::IDLE);
    }

    #[test]
    fn explicit_phase_spinner_stays_backward_compatible() {
        let desc = SpinnerDesc::new(Rect::new(0.0, 0.0, 24.0, 24.0), 0.25);
        assert!(!desc.is_spinning());
        assert!((desc.phase - 0.25).abs() < 1e-6);

        let mut state = desc.initial_state();
        let outcome = desc.tick(&mut state, 0.2, MotionPolicy::default());
        assert_eq!(outcome, WidgetTickOutcome::IDLE);
        assert_eq!(state.phase(), 0.0);
    }
}
