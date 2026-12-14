//! RadialGauge：环形刻度仪表。
//!
//! 对齐 WCT `RadialGauge` 视觉结构：透明背景（无实心灰底圆）、10px 粗圆弧轨道（-150°..+150°）、
//! 带圆头的强调色已走弧、内部短径向刻度线、从圆心出发的圆头指针以及焦点环。

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPayload, GpuPrimitiveInstance};
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{arc_stroke, curve_stroke, glyphs as emit_glyphs};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

/// 默认刻度数量。
pub const RADIAL_GAUGE_SEGMENTS: usize = 12;
/// 中心轴半径。
pub const RADIAL_GAUGE_HUB: f32 = 6.0;
/// 指针长度占半径的比例（160px 表盘约 46px）。
pub const RADIAL_GAUGE_NEEDLE: f32 = 0.575;
/// 圆弧拟合分段数（固定数量以保证跨状态图元池稳定）。
const ARC_SEGMENTS: usize = 12;
/// 内部短刻度数量（对齐 WCT 默认 `TickSpacing = 15` 覆盖 0..100 的 7 枚刻度）。
const INNER_TICKS: usize = 7;

/// 环形仪表描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct RadialGaugeDesc {
    /// 控件矩形。
    pub rect: Rect,
    /// 归一化数值 `0.0..=1.0`。
    pub value_norm: f32,
    /// 刻度数量。
    pub segments: usize,
    /// 无障碍标签。
    pub label: String,
    /// 禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
}

impl RadialGaugeDesc {
    /// 创建数值为 0 的环形仪表。
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            value_norm: 0.0,
            segments: RADIAL_GAUGE_SEGMENTS,
            label: "Gauge".to_owned(),
            disabled: false,
            z: 720,
        }
    }

    /// 设置归一化数值，自动夹紧。
    #[must_use]
    pub fn value_norm(mut self, value: f32) -> Self {
        self.value_norm = value.clamp(0.0, 1.0);
        self
    }

    /// 设置刻度数量（至少 3）。
    #[must_use]
    pub fn with_segments(mut self, segments: usize) -> Self {
        self.segments = segments.max(3);
        self
    }

    /// 设置为禁用状态。
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 圆心。
    #[must_use]
    pub fn center(&self) -> unbound_math::Vec2 {
        self.rect.center()
    }

    /// 半径。
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.rect.width().min(self.rect.height()) * 0.5
    }

    /// 起始角（弧度）：标准屏幕坐标系下 `120°`（对应钟面 12 点逆时针 150°）。
    #[must_use]
    fn start_angle() -> f32 {
        std::f32::consts::FRAC_PI_3 * 2.0
    }

    /// 总扫角（弧度）：`300°`（从 -150° 顺时针扫到 +150°）。
    #[must_use]
    fn sweep_angle() -> f32 {
        std::f32::consts::FRAC_PI_3 * 5.0
    }

    /// 指针方向角（弧度），从 120° 顺时针扫到 420°。
    #[must_use]
    pub fn needle_angle(&self) -> f32 {
        Self::start_angle() + self.value_norm.clamp(0.0, 1.0) * Self::sweep_angle()
    }

    /// 指针末端坐标。
    #[must_use]
    pub fn needle_tip(&self) -> unbound_math::Vec2 {
        let center = self.center();
        let length = self.radius() * RADIAL_GAUGE_NEEDLE;
        let angle = self.needle_angle();
        unbound_math::Vec2::new(
            center.x + angle.cos() * length,
            center.y + angle.sin() * length,
        )
    }

    /// 第 `index` 个刻度的矩形。
    #[must_use]
    pub fn tick_rect(&self, index: usize) -> Rect {
        let count = self.segments.max(1);
        let fraction = index as f32 / count as f32;
        let angle = Self::start_angle() + fraction * Self::sweep_angle();
        let center = self.center();
        let distance = self.radius() * 0.88;
        Rect::new(
            center.x + angle.cos() * distance - 1.5,
            center.y + angle.sin() * distance - 1.5,
            3.0,
            3.0,
        )
    }
}

/// 使用单图元解析圆弧绘制圆弧（天然带圆头端帽，无分段接缝）。
#[allow(clippy::too_many_arguments)]
fn emit_arc(
    center: unbound_math::Vec2,
    radius: f32,
    start_angle: f32,
    sweep: f32,
    thickness: f32,
    color: Token,
    opacity: f32,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<GpuPayload>,
) {
    arc_stroke(
        [center.x, center.y],
        radius,
        start_angle,
        sweep,
        thickness,
        color,
        opacity,
        z,
        primitives,
        payloads,
    );
}

/// 输出环形仪表的图元、命中区域与语义节点。
#[must_use]
pub fn emit_radial_gauge(
    node: u64,
    desc: &RadialGaugeDesc,
    control: ControlState,
    label_glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let disabled = control.disabled || desc.disabled;
    let hovered = !disabled && control.phase == PointerPhase::Hovered;
    let center = desc.center();
    let radius = desc.radius();
    let stroke = (radius * 0.125).clamp(4.0, 12.0);
    let arc_radius = (radius - stroke * 0.5 - 0.5).max(4.0);

    let mut primitives =
        Vec::with_capacity(ARC_SEGMENTS * 2 + INNER_TICKS + 3 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(ARC_SEGMENTS * 2 + INNER_TICKS + 2 + label_glyphs.len());

    // 1. 粗弧轨道（无实心灰底圆）。
    let track_opacity = if disabled { 0.45 } else { 1.0 };
    emit_arc(
        center,
        arc_radius,
        RadialGaugeDesc::start_angle(),
        RadialGaugeDesc::sweep_angle(),
        stroke,
        Token::HOVER,
        track_opacity,
        z,
        &mut primitives,
        &mut payloads,
    );

    // 2. 强调色已走弧（带圆头端帽，禁用态降低不透明度以匹配 WinUI）。
    let active_sweep = desc.value_norm.clamp(0.0, 1.0) * RadialGaugeDesc::sweep_angle();
    let active_opacity = if active_sweep <= 1e-4 {
        0.0
    } else if disabled {
        0.31
    } else {
        0.96
    };
    let active_token = if hovered {
        Token::PRIMARY_HOVER
    } else {
        Token::PRIMARY
    };
    emit_arc(
        center,
        arc_radius,
        RadialGaugeDesc::start_angle(),
        active_sweep.max(1e-3),
        stroke,
        active_token,
        active_opacity,
        z + 1,
        &mut primitives,
        &mut payloads,
    );

    // 3. 内部短径向刻度线。
    let tick_r0 = radius * 0.705;
    let tick_r1 = radius * 0.755;
    let tick_opacity = if disabled { 0.25 } else { 0.55 };
    let tick_step = RadialGaugeDesc::sweep_angle() * 0.15;
    for index in 0..INNER_TICKS {
        // dot-stamp-ok: 径向直线刻度而非圆弧折线逼近
        let angle = RadialGaugeDesc::start_angle() + index as f32 * tick_step;
        let start = [
            center.x + angle.cos() * tick_r0,
            center.y + angle.sin() * tick_r0,
        ];
        let end = [
            center.x + angle.cos() * tick_r1,
            center.y + angle.sin() * tick_r1,
        ];
        curve_stroke(
            start,
            end,
            1.5,
            Token::TEXT_SECONDARY,
            z + 2,
            &mut primitives,
            &mut payloads,
        );
        if let Some(last) = primitives.last_mut() {
            last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 2, tick_opacity);
        }
    }

    // 4. 从圆心出发的圆头指针。
    let tip = desc.needle_tip();
    let needle_opacity = if disabled { 0.31 } else { 0.81 };
    curve_stroke(
        [center.x, center.y],
        [tip.x, tip.y],
        3.0,
        active_token,
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    if let Some(last) = primitives.last_mut() {
        last.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z + 3, needle_opacity);
    }

    emit_glyphs(
        label_glyphs,
        if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        },
        z + 4,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, radius));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(z), rect).with_cursor(CursorKind::Pointer)
        }),
        a11y: Some({
            let a11y_label = if desc.label.is_empty() {
                "Gauge".to_owned()
            } else {
                desc.label.clone()
            };
            let pct = f64::from(desc.value_norm.clamp(0.0, 1.0) * 100.0);
            A11yNode::new(Role::ProgressIndicator, a11y_label, rect)
                .clickable()
                .disabled(disabled)
                .with_value(format!("{pct:.0}%"))
                .with_numeric_value(pct)
                .with_numeric_range(0.0, 100.0, None)
        }),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> RadialGaugeDesc {
        RadialGaugeDesc::new(Rect::new(0.0, 0.0, 160.0, 160.0))
    }

    #[test]
    fn the_needle_sweeps_with_the_value() {
        let low = desc().value_norm(0.0);
        let high = desc().value_norm(1.0);
        assert!((high.needle_angle() - low.needle_angle()).abs() > 1.0);
        assert_ne!(low.needle_tip().x.round(), high.needle_tip().x.round());
    }

    #[test]
    fn ticks_sit_on_the_dial_ring() {
        let d = desc();
        let center = d.center();
        for index in 0..d.segments {
            let tick = d.tick_rect(index);
            let distance = (tick.center().x - center.x).hypot(tick.center().y - center.y);
            assert!((distance - d.radius() * 0.88).abs() < 0.5);
        }
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let d = desc().value_norm(0.6);
        let mut counts = Vec::new();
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
                        counts.push(emit_radial_gauge(1, &d, state, &mut []).primitives.len());
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }
}
