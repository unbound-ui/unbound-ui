//! Spec #1755 / ADR-0124 运行期外框度量、焦点显示策略与声明式同心圆角回归测试。

use unbound_app::FocusVisualPolicy;
use unbound_app::prelude::*;
use unbound_gpu::{GpuPrimitiveInstance, PrimFlags, PrimType, pack_rgba8};
use unbound_math::f16;
use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings, OutlineSettings};

fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}

fn find_stroke_by_rgba(
    primitives: &[GpuPrimitiveInstance],
    rgba: [u8; 4],
) -> Option<&GpuPrimitiveInstance> {
    let packed = pack_rgba8(rgba);
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::Stroke
            && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) != 0
            && p.border_token_or_tex == packed
    })
}

fn find_stroke_by_token(
    primitives: &[GpuPrimitiveInstance],
    token: Token,
) -> Option<&GpuPrimitiveInstance> {
    let raw = u32::from(token.raw());
    primitives.iter().find(|p| {
        let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(p.prim_type_and_flags);
        ty == PrimType::Stroke
            && (flags & PrimFlags::DIRECT_RGBA_BORDER.bits()) == 0
            && p.border_token_or_tex == raw
    })
}

#[derive(Clone, Debug)]
struct SelectedOutlineProbeWidget {
    radius: f32,
}

impl unbound_widgets::UiWidget for SelectedOutlineProbeWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        Vec2::new(120.0, 60.0)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: unbound_widgets::ControlState,
        _state: &Self::State,
        _text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> unbound_widgets::WidgetOutput {
        let mut out = unbound_widgets::WidgetOutput::default();
        out.primitives
            .push(unbound_widgets::primitive::outset_outline(
                rect,
                self.radius,
                Token::PRIMARY,
                2.0,
                0.0,
                1.0,
                40,
            ));
        out.record_outset_outline(unbound_widgets::OutsetOutlineSpec::uniform(
            0,
            rect,
            self.radius,
            unbound_widgets::OutlineWidthRole::Primary,
        ));
        out
    }
}

struct RuntimeOutlineSyncApp;

const RUNTIME_OUTLINE_PROBE_KEY: u64 = 481;
const RUNTIME_FOCUS_BTN_KEY: u64 = 482;

impl Application for RuntimeOutlineSyncApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            480,
            RawNodeDesc::container()
                .size(400.0, 200.0)
                .column()
                .gap(16.0)
                .padding(unbound_abi::Edges::all(20.0)),
            |ui| {
                ui.add_with_layout(
                    RUNTIME_OUTLINE_PROBE_KEY,
                    RawNodeDesc::container().size(120.0, 60.0),
                    SelectedOutlineProbeWidget { radius: 8.0 },
                );
                ui.button(
                    RUNTIME_FOCUS_BTN_KEY,
                    ButtonDesc::new(Rect::ZERO, "Probe").with_variant(ButtonVariant::Primary),
                );
            },
        );
    }
}

#[test]
fn runtime_syncs_outline_metrics_and_focus_policy_to_collector_and_sandbox() {
    let mut harness = HeadlessTestHarness::new(RuntimeOutlineSyncApp, 400, 200);
    harness
        .runtime_mut()
        .context_mut()
        .set_focus_visual_policy(FocusVisualPolicy::Always);
    harness
        .runtime_mut()
        .focus_node(Some(RUNTIME_FOCUS_BTN_KEY));
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    // 默认度量（primary_width = 2.0, outset_gap = 0.0）下选中外框与焦点环均按默认宽度渲染。
    {
        let prims = &harness.runtime().scene().primitives;
        let sel = find_stroke_by_token(prims, Token::PRIMARY)
            .expect("selected outset outline must be emitted");
        assert!(approx_eq(f16::f16_to_f32(sel.border_width), 2.0, 0.05));
        let radii = f16::unpack_radii(sel.corner_radii);
        assert!(approx_eq(radii[0], 10.0, 0.1));

        let focus = find_stroke_by_token(prims, Token::FOCUS_RING)
            .expect("focus ring outer stroke must be emitted under FocusVisualPolicy::Always");
        assert!(approx_eq(f16::f16_to_f32(focus.border_width), 2.0, 0.05));
    }

    // 运行期动态修改外框宽度与外扩贴合间距，主帧与离屏沙盒快照均须实时生效。
    let custom = OutlineSettings {
        primary_width: 3.5,
        outset_gap: 2.0,
    };
    let expected_metrics = custom.metrics();
    harness
        .runtime_mut()
        .context_mut()
        .set_outline_settings(custom);
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    {
        let prims = &harness.runtime().scene().primitives;
        let sel = find_stroke_by_token(prims, Token::PRIMARY)
            .expect("selected outset outline must be emitted after metrics update");
        assert!(
            approx_eq(
                f16::f16_to_f32(sel.border_width),
                expected_metrics.selection_outline_width,
                0.05
            ),
            "runtime collector must sync outline_metrics to widget outset_outline"
        );
        let radii = f16::unpack_radii(sel.corner_radii);
        // expand = 2.0 + 3.5 = 5.5 -> outer radius = 8.0 + 5.5 = 13.5
        assert!(
            approx_eq(radii[0], 13.5, 0.15),
            "expected concentric outer radius 13.5, got {}",
            radii[0]
        );

        let focus = find_stroke_by_token(prims, Token::FOCUS_RING)
            .expect("focus ring outer stroke must remain visible");
        assert!(
            approx_eq(
                f16::f16_to_f32(focus.border_width),
                expected_metrics.focus_ring_outer_width,
                0.05
            ),
            "runtime collector must sync outline_metrics to FocusRing"
        );
    }

    // 离屏沙盒收集器同样继承运行期外框度量。
    let snap = harness.runtime_mut().build_offscreen_sandbox_snapshot(
        Vec2::new(400.0, 200.0),
        |_state, ui| {
            ui.add_with_layout(
                RUNTIME_OUTLINE_PROBE_KEY,
                RawNodeDesc::container().size(120.0, 60.0),
                SelectedOutlineProbeWidget { radius: 8.0 },
            );
        },
    );
    let sb_sel = find_stroke_by_token(&snap.primitives, Token::PRIMARY)
        .expect("sandbox snapshot must emit selected outset outline");
    assert!(
        approx_eq(
            f16::f16_to_f32(sb_sel.border_width),
            expected_metrics.selection_outline_width,
            0.05
        ),
        "sandbox collector must inherit runtime outline_metrics"
    );
    assert!(
        approx_eq(f16::unpack_radii(sb_sel.corner_radii)[0], 13.5, 0.15),
        "sandbox collector must resolve concentric outer radius with runtime metrics"
    );

    // 切换 FocusVisualPolicy::Never 后仅抑制焦点环，绝不隐藏选中外框。
    harness
        .runtime_mut()
        .context_mut()
        .set_focus_visual_policy(FocusVisualPolicy::Never);
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    let prims = &harness.runtime().scene().primitives;
    assert!(
        find_stroke_by_token(prims, Token::FOCUS_RING).is_none(),
        "FocusVisualPolicy::Never must suppress FocusRing emission in runtime"
    );
    let sel = find_stroke_by_token(prims, Token::PRIMARY)
        .expect("FocusVisualPolicy::Never must keep selection outline visible");
    assert!(approx_eq(
        f16::f16_to_f32(sel.border_width),
        expected_metrics.selection_outline_width,
        0.05
    ));
}

struct DeclarativeConcentricOutlineApp;

const CONCENTRIC_ROUNDED_RGBA: [u8; 4] = [210, 40, 40, 255];
const CONCENTRIC_SHARP_RGBA: [u8; 4] = [40, 190, 60, 255];

impl Application for DeclarativeConcentricOutlineApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        ui.container(
            490,
            RawNodeDesc::container()
                .size(400.0, 200.0)
                .row()
                .gap(20.0)
                .padding(unbound_abi::Edges::all(20.0)),
            |ui| {
                ui.container(
                    491,
                    RawNodeDesc::container()
                        .size(120.0, 80.0)
                        .radius(8.0)
                        .outline_rgba(CONCENTRIC_ROUNDED_RGBA, 3.0)
                        .outline_offset(2.0),
                    |_| {},
                );
                ui.container(
                    492,
                    RawNodeDesc::container()
                        .size(120.0, 80.0)
                        .radius(0.0)
                        .outline_rgba(CONCENTRIC_SHARP_RGBA, 3.0)
                        .outline_offset(2.0),
                    |_| {},
                );
            },
        );
    }
}

#[test]
fn declarative_box_outline_uses_concentric_radii_without_double_scaling() {
    let mut harness = HeadlessTestHarness::new(DeclarativeConcentricOutlineApp, 400, 200);

    // 1. XiaomiAlive + Generous (1.5x): inner = 8.0 * 1.5 = 12.0, expand = 2.0 + 3.0 = 5.0
    //    -> outer = 17.0（绝不可被二次乘算为 (8 + 5) * 1.5 = 19.5），且保留超椭圆曲率 n = 3.0。
    let generous_squircle = CornerSettings {
        preset: CornerPreset::XiaomiAlive,
        radius_scale: CornerRadiusScale::Generous,
        ..CornerSettings::default()
    };
    harness
        .runtime_mut()
        .context_mut()
        .set_corner_settings(generous_squircle);
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    {
        let prims = &harness.runtime().scene().primitives;
        let rounded = find_stroke_by_rgba(prims, CONCENTRIC_ROUNDED_RGBA)
            .expect("rounded BoxOutline stroke must exist");
        let radii = f16::unpack_radii(rounded.corner_radii);
        for (idx, r) in radii.iter().enumerate() {
            assert!(
                approx_eq(*r, 17.0, 0.15),
                "corner {idx}: expected concentric outer radius 17.0 (no double scaling), got {r}"
            );
        }
        assert!(
            approx_eq(rounded.corner_n(), generous_squircle.effective_n(), 0.15),
            "BoxOutline must preserve superellipse curvature n ({}), got {}",
            generous_squircle.effective_n(),
            rounded.corner_n()
        );

        // 内圆角为 0.0 时即使处于 Generous 缩放，外框圆角也必须强制为 0.0。
        let sharp_inner = find_stroke_by_rgba(prims, CONCENTRIC_SHARP_RGBA)
            .expect("zero-radius BoxOutline stroke must exist");
        for r in f16::unpack_radii(sharp_inner.corner_radii) {
            assert!(
                approx_eq(r, 0.0, 1e-4),
                "zero inner radius must keep outer radius 0.0, got {r}"
            );
        }
    }

    // 2. CornerPreset::Sharp 强制外框圆角归零。
    harness
        .runtime_mut()
        .context_mut()
        .set_corner_settings(CornerSettings {
            preset: CornerPreset::Sharp,
            radius_scale: CornerRadiusScale::Generous,
            ..CornerSettings::default()
        });
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    {
        let prims = &harness.runtime().scene().primitives;
        let rounded = find_stroke_by_rgba(prims, CONCENTRIC_ROUNDED_RGBA)
            .expect("BoxOutline stroke must exist under Sharp");
        for r in f16::unpack_radii(rounded.corner_radii) {
            assert!(
                approx_eq(r, 0.0, 1e-4),
                "Sharp preset must force BoxOutline outer radius to 0.0, got {r}"
            );
        }
    }

    // 3. CornerRadiusScale::None 同样强制外框圆角归零。
    harness
        .runtime_mut()
        .context_mut()
        .set_corner_settings(CornerSettings {
            preset: CornerPreset::CssRound,
            radius_scale: CornerRadiusScale::None,
            ..CornerSettings::default()
        });
    harness.runtime_mut().invalidate_paint();
    let _ = harness.step_frame(1.0 / 60.0);

    let prims = &harness.runtime().scene().primitives;
    let rounded = find_stroke_by_rgba(prims, CONCENTRIC_ROUNDED_RGBA)
        .expect("BoxOutline stroke must exist under CornerRadiusScale::None");
    for r in f16::unpack_radii(rounded.corner_radii) {
        assert!(
            approx_eq(r, 0.0, 1e-4),
            "CornerRadiusScale::None must force BoxOutline outer radius to 0.0, got {r}"
        );
    }
}
