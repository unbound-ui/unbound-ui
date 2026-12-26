
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType, SubElement};
use unbound_math::corner::CORNER_N_ROUND;
use unbound_math::{Rect, Vec2};
use unbound_theme::{CornerContext, CornerRole, CornerSettings, Token};

use crate::ergonomics::{TextCtx, UiWidget};
use crate::primitive::{circle, instance, outlined, surface};
use crate::{ControlState, WidgetOutput};

pub const CORNER_PREVIEW_WIDTH: f32 = 280.0;

pub const CORNER_PREVIEW_HEIGHT: f32 = 196.0;

pub const CORNER_PREVIEW_FRAME_RADIUS: f32 = 6.0;

pub const CORNER_PREVIEW_HERO_BASE_RADIUS: f32 = 32.0;

pub const CORNER_PREVIEW_REFERENCE_N_EPSILON: f32 = 0.05;

pub const CORNER_PREVIEW_REFERENCE_MIN_RADIUS: f32 = 0.5;

#[derive(Clone, Debug, PartialEq)]
pub struct CornerPreviewDesc {
    pub settings: CornerSettings,
    pub label: Option<String>,
    pub width: f32,
    pub height: f32,
    pub z: u16,
}

impl Default for CornerPreviewDesc {
    fn default() -> Self {
        Self {
            settings: CornerSettings::default(),
            label: None,
            width: CORNER_PREVIEW_WIDTH,
            height: CORNER_PREVIEW_HEIGHT,
            z: 700,
        }
    }
}

impl CornerPreviewDesc {
    #[must_use]
    pub const fn new(settings: CornerSettings) -> Self {
        Self {
            settings,
            label: None,
            width: CORNER_PREVIEW_WIDTH,
            height: CORNER_PREVIEW_HEIGHT,
            z: 700,
        }
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.width = if width.is_finite() && width > 0.0 {
            width
        } else {
            CORNER_PREVIEW_WIDTH
        };
        self.height = if height.is_finite() && height > 0.0 {
            height
        } else {
            CORNER_PREVIEW_HEIGHT
        };
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn effective_size(&self) -> Vec2 {
        let w = if self.width.is_finite() && self.width > 0.0 {
            self.width
        } else {
            CORNER_PREVIEW_WIDTH
        };
        let h = if self.height.is_finite() && self.height > 0.0 {
            self.height
        } else {
            CORNER_PREVIEW_HEIGHT
        };
        Vec2::new(w, h)
    }

    #[must_use]
    pub fn effective_hero_radius(&self, hero_size: f32) -> f32 {
        if !hero_size.is_finite() || hero_size <= 0.0 {
            return 0.0;
        }
        let scale = self.settings.effective_radius_scale();
        if !scale.is_finite() || scale <= 0.0 {
            return 0.0;
        }
        (CORNER_PREVIEW_HERO_BASE_RADIUS * scale).clamp(0.0, hero_size * 0.5)
    }

    #[must_use]
    pub fn hero_radius_for_rect(&self, rect: Rect) -> f32 {
        let Some(layout) = PreviewLayout::compute(rect) else {
            return 0.0;
        };
        if layout.hero_size <= 1.0 {
            return 0.0;
        }
        self.effective_hero_radius(layout.hero_size)
    }

    #[must_use]
    pub fn shows_css_reference(&self, hero_radius: f32) -> bool {
        let eff_n = self.settings.effective_n();
        hero_radius.is_finite()
            && hero_radius > CORNER_PREVIEW_REFERENCE_MIN_RADIUS
            && eff_n.is_finite()
            && (eff_n - CORNER_N_ROUND).abs() >= CORNER_PREVIEW_REFERENCE_N_EPSILON
    }

    #[must_use]
    pub fn shows_css_reference_for_rect(&self, rect: Rect) -> bool {
        self.shows_css_reference(self.hero_radius_for_rect(rect))
    }

    #[must_use]
    pub fn a11y_label(&self) -> String {
        if let Some(custom) = self.label.as_deref().filter(|s| !s.is_empty()) {
            return custom.to_owned();
        }
        if self.settings.is_sharp() {
            format!(
                "Corner style preview: {}, scale {}, sharp 0px",
                self.settings.preset.name(),
                self.settings.radius_scale.name(),
            )
        } else {
            format!(
                "Corner style preview: {}, scale {} ({:.2}x), n = {:.2}",
                self.settings.preset.name(),
                self.settings.radius_scale.name(),
                self.settings.effective_radius_scale(),
                self.settings.effective_n(),
            )
        }
    }
}

#[inline]
fn is_valid_rect(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.x.is_finite()
        && rect.size.y.is_finite()
        && rect.size.x > 0.0
        && rect.size.y > 0.0
}

#[derive(Clone, Copy, Debug)]
struct PreviewLayout {
    inner_x: f32,
    inner_y: f32,
    inner_w: f32,
    inner_h: f32,
    gap: f32,
    has_right_zone: bool,
    left_w: f32,
    hero_size: f32,
}

impl PreviewLayout {
    fn compute(rect: Rect) -> Option<Self> {
        if !is_valid_rect(rect) {
            return None;
        }
        let pad = (rect.size.x.min(rect.size.y) * 0.08).clamp(4.0, 14.0);
        let inner_w = (rect.size.x - pad * 2.0).max(0.0);
        let inner_h = (rect.size.y - pad * 2.0).max(0.0);
        if inner_w <= 2.0 || inner_h <= 2.0 {
            return None;
        }
        let gap = (rect.size.x * 0.05).clamp(6.0, 16.0).min(inner_w * 0.25);
        let has_right_zone = inner_w >= 80.0;
        let left_w = if has_right_zone {
            ((inner_w - gap) * 0.52).max(0.0)
        } else {
            inner_w
        };
        let hero_size = left_w.min(inner_h).clamp(0.0, 132.0);
        Some(Self {
            inner_x: rect.origin.x + pad,
            inner_y: rect.origin.y + pad,
            inner_w,
            inner_h,
            gap,
            has_right_zone,
            left_w,
            hero_size,
        })
    }
}

#[must_use]
pub fn emit_corner_preview(desc: &CornerPreviewDesc, rect: Rect) -> WidgetOutput {
    if !is_valid_rect(rect) {
        return WidgetOutput::default();
    }

    let z = desc.z;
    let z1 = z.saturating_add(1);
    let z2 = z.saturating_add(2);
    let eff_n = desc.settings.effective_n();
    let corner_ctx = CornerContext::new(desc.settings);
    let control_corner = corner_ctx.resolve_role(CornerRole::Control);

    let mut primitives = Vec::with_capacity(11);

    let frame_radius = CORNER_PREVIEW_FRAME_RADIUS
        .min(rect.size.x * 0.5)
        .min(rect.size.y * 0.5);
    primitives.push(
        outlined(
            rect,
            frame_radius,
            Token::SURFACE_SUNKEN,
            Token::CARD_BORDER,
            1.0,
            0.0,
            z,
        )
        .with_corner_n(CORNER_N_ROUND)
        .with_corner_exempt(),
    );

    if let Some(layout) = PreviewLayout::compute(rect) {
        let PreviewLayout {
            inner_x,
            inner_y,
            inner_w,
            inner_h,
            gap,
            has_right_zone,
            left_w,
            hero_size,
        } = layout;

        if hero_size > 1.0 {
            let hero_x = inner_x + (left_w - hero_size) * 0.5;
            let hero_y = inner_y + (inner_h - hero_size) * 0.5;
            let hero_rect = Rect::new(hero_x, hero_y, hero_size, hero_size);
            let hero_radius = desc.effective_hero_radius(hero_size);

            primitives.push(
                outlined(
                    hero_rect,
                    hero_radius,
                    Token::PRIMARY_SOFT,
                    Token::PRIMARY,
                    1.5,
                    0.0,
                    z1,
                )
                .with_corner_n(eff_n)
                .with_corner_exempt(),
            );

            if desc.shows_css_reference(hero_radius) {
                let mut ref_contour = instance(
                    hero_rect,
                    [hero_radius; 4],
                    Token::NONE,
                    Token::ON_SURFACE_MUTED,
                    1.5,
                    0.0,
                    PrimType::Stroke,
                    SubElement::Border,
                    z2,
                )
                .with_corner_n(CORNER_N_ROUND)
                .with_corner_exempt();
                ref_contour.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(z2, 0.85);
                primitives.push(ref_contour);
            }
        }

        if has_right_zone {
            let right_x = inner_x + left_w + gap;
            let right_w = (inner_w - left_w - gap).max(0.0);
            if right_w >= 20.0 && inner_h >= 36.0 {
                let item_gap = (inner_h * 0.08).clamp(6.0, 12.0);
                let btn_h = (inner_h * 0.22).clamp(16.0, 26.0);
                let input_h = (inner_h * 0.22).clamp(16.0, 26.0);
                let switch_h = (inner_h * 0.16).clamp(12.0, 20.0);
                let group_h = (btn_h + input_h + switch_h + item_gap * 2.0).min(inner_h);
                let group_y = inner_y + (inner_h - group_h) * 0.5;

                let control_base_r = control_corner.radii[0];

                let btn_rect = Rect::new(right_x, group_y, right_w, btn_h);
                let btn_radius = control_base_r.min(btn_h * 0.5).min(right_w * 0.5);
                primitives.push(
                    surface(btn_rect, btn_radius, Token::PRIMARY, z1)
                        .with_corner_n(eff_n)
                        .with_corner_exempt(),
                );
                let btn_bar_w = (right_w * 0.46).min((right_w - 8.0).max(0.0));
                let btn_bar_h = 3.0_f32.min(btn_h * 0.3);
                if btn_bar_w > 2.0 && btn_bar_h > 0.5 {
                    let bar_rect = Rect::new(
                        btn_rect.origin.x + (right_w - btn_bar_w) * 0.5,
                        btn_rect.origin.y + (btn_h - btn_bar_h) * 0.5,
                        btn_bar_w,
                        btn_bar_h,
                    );
                    primitives.push(
                        surface(bar_rect, btn_bar_h * 0.5, Token::ON_PRIMARY, z2)
                            .with_corner_n(CORNER_N_ROUND)
                            .with_corner_exempt(),
                    );
                }

                let input_y = btn_rect.max().y + item_gap;
                if input_y + input_h <= inner_y + inner_h + 0.5 {
                    let input_rect = Rect::new(right_x, input_y, right_w, input_h);
                    let input_radius = control_base_r.min(input_h * 0.5).min(right_w * 0.5);
                    primitives.push(
                        outlined(
                            input_rect,
                            input_radius,
                            Token::INPUT_BG,
                            Token::CONTROL_STROKE,
                            1.0,
                            0.0,
                            z1,
                        )
                        .with_corner_n(eff_n)
                        .with_corner_exempt(),
                    );
                    let ph_w = (right_w * 0.58).min((right_w - 12.0).max(0.0));
                    let ph_h = 3.0_f32.min(input_h * 0.3);
                    if ph_w > 2.0 && ph_h > 0.5 {
                        let ph_rect = Rect::new(
                            input_rect.origin.x + 6.0,
                            input_rect.origin.y + (input_h - ph_h) * 0.5,
                            ph_w,
                            ph_h,
                        );
                        primitives.push(
                            surface(ph_rect, ph_h * 0.5, Token::ON_SURFACE_MUTED, z2)
                                .with_corner_n(CORNER_N_ROUND)
                                .with_corner_exempt(),
                        );
                    }

                    let sw_y = input_rect.max().y + item_gap;
                    if sw_y + switch_h <= inner_y + inner_h + 0.5 {
                        let sw_w = (switch_h * 2.0).min(right_w);
                        let sw_rect = Rect::new(right_x, sw_y, sw_w, switch_h);
                        let sw_radius = switch_h * 0.5;
                        primitives.push(
                            surface(sw_rect, sw_radius, Token::PRIMARY, z1)
                                .with_corner_n(CORNER_N_ROUND)
                                .with_corner_exempt(),
                        );

                        let inset = (switch_h * 0.18).clamp(2.0, 4.0);
                        let knob_d = (switch_h - inset * 2.0).max(4.0).min(sw_w);
                        let knob_rect = Rect::new(
                            (sw_rect.max().x - inset - knob_d).max(sw_rect.origin.x),
                            sw_rect.origin.y + (switch_h - knob_d) * 0.5,
                            knob_d,
                            knob_d,
                        );
                        primitives.push(circle(knob_rect, Token::CONTROL_THUMB_ON, z2));

                        let label_x = sw_rect.max().x + 8.0;
                        let label_w = (right_x + right_w - label_x).min(right_w * 0.42);
                        let label_h = 3.0_f32.min(switch_h * 0.3);
                        if label_w >= 8.0 && label_h > 0.5 {
                            let label_rect = Rect::new(
                                label_x,
                                sw_rect.origin.y + (switch_h - label_h) * 0.5,
                                label_w,
                                label_h,
                            );
                            primitives.push(
                                surface(label_rect, label_h * 0.5, Token::ON_SURFACE_MUTED, z2)
                                    .with_corner_n(CORNER_N_ROUND)
                                    .with_corner_exempt(),
                            );
                        }
                    }
                }
            }
        }
    }

    let mut a11y = A11yNode::new(Role::Image, desc.a11y_label(), rect);
    a11y.read_only = true;

    WidgetOutput {
        primitives,
        a11y: Some(a11y),
        ..WidgetOutput::default()
    }
}

impl UiWidget for CornerPreviewDesc {
    type State = ();

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.effective_size()
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        emit_corner_preview(self, rect)
    }
}

#[cfg(test)]
mod tests {
    use accesskit::Role;
    use unbound_gpu::data::PrimType;
    use unbound_math::corner::{CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND};
    use unbound_math::{Rect, f16};
    use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings, Token};

    use crate::corner_preview::{
        CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH, CornerPreviewDesc, emit_corner_preview,
    };

    fn preview_rect() -> Rect {
        Rect::new(12.0, 16.0, CORNER_PREVIEW_WIDTH, CORNER_PREVIEW_HEIGHT)
    }

    #[test]
    fn all_presets_and_scales_emit_corner_exempt_primitives_within_bounds() {
        let rect = preview_rect();
        for preset in CornerPreset::ALL {
            for scale in CornerRadiusScale::ALL {
                let settings = CornerSettings {
                    preset,
                    radius_scale: scale,
                    custom_n: 4.5,
                };
                let desc = CornerPreviewDesc::new(settings);
                let out = emit_corner_preview(&desc, rect);

                assert!(
                    !out.primitives.is_empty(),
                    "preset={preset:?}, scale={scale:?} must emit primitives"
                );
                assert!(
                    out.hit.is_none(),
                    "CornerPreview must remain hit-transparent"
                );
                assert!(!out.focusable, "CornerPreview must not be focusable");

                let a11y = out
                    .a11y
                    .as_ref()
                    .expect("CornerPreview must emit read-only A11yNode");
                assert_eq!(a11y.role, Role::Image);
                assert!(a11y.read_only);
                assert!(!a11y.focusable);
                assert!(!a11y.label.is_empty());

                for prim in &out.primitives {
                    assert!(
                        prim.is_corner_exempt(),
                        "every CornerPreview primitive must set PrimFlags::CORNER_EXEMPT"
                    );
                    let x = prim.local_pos[0];
                    let y = prim.local_pos[1];
                    let w = prim.size[0];
                    let h = prim.size[1];
                    assert!(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite());
                    assert!(w >= 0.0 && h >= 0.0);
                    assert!(x >= rect.origin.x - 0.5 && y >= rect.origin.y - 0.5);
                    assert!(x + w <= rect.max().x + 0.5 && y + h <= rect.max().y + 0.5);
                }
            }
        }
    }

    #[test]
    fn sharp_and_none_zero_non_exempt_radii_while_preserving_pill_switch() {
        let rect = preview_rect();
        let sharp_cases = [
            CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::Generous,
                custom_n: 4.5,
            },
            CornerSettings {
                preset: CornerPreset::IosSquircle,
                radius_scale: CornerRadiusScale::None,
                custom_n: 4.5,
            },
        ];

        for settings in sharp_cases {
            let out = emit_corner_preview(&CornerPreviewDesc::new(settings), rect);

            let hero = out
                .primitives
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY_SOFT.raw()))
                .expect("hero specimen must be emitted");
            assert_eq!(f16::unpack_radii(hero.corner_radii), [0.0; 4]);

            let mini_input = out
                .primitives
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::INPUT_BG.raw()))
                .expect("mini input must be emitted");
            assert_eq!(f16::unpack_radii(mini_input.corner_radii), [0.0; 4]);

            let mini_button = out
                .primitives
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()) && p.size[0] > 60.0)
                .expect("mini accent button must be emitted");
            assert_eq!(f16::unpack_radii(mini_button.corner_radii), [0.0; 4]);

            let pill_knob = out
                .primitives
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_THUMB_ON.raw()))
                .expect("pill switch thumb must be emitted");
            let knob_r = f16::unpack_radii(pill_knob.corner_radii)[0];
            assert!(
                knob_r > 1.5,
                "pill switch thumb must remain circular in sharp mode, got {knob_r}"
            );
            assert!((pill_knob.corner_n() - CORNER_N_ROUND).abs() < 1e-4);

            let pill_track = out
                .primitives
                .iter()
                .find(|p| {
                    p.fill_token_or_uv == u32::from(Token::PRIMARY.raw()) && p.size[0] <= 48.0
                })
                .expect("pill switch track must be emitted");
            let track_r = f16::unpack_radii(pill_track.corner_radii)[0];
            assert!(
                track_r >= pill_track.size[1] * 0.45,
                "pill switch track must keep full capsule radius, got {track_r}"
            );
            assert!((pill_track.corner_n() - CORNER_N_ROUND).abs() < 1e-4);
        }
    }

    #[test]
    fn css_reference_contour_visibility_follows_n_and_radius_thresholds() {
        let rect = preview_rect();

        let css_out = emit_corner_preview(
            &CornerPreviewDesc::new(CornerSettings {
                preset: CornerPreset::CssRound,
                radius_scale: CornerRadiusScale::Standard,
                custom_n: CORNER_N_ROUND,
            }),
            rect,
        );
        assert!(
            !css_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Stroke),
            "CssRound (n = 2.0) must not emit redundant CSS reference contour"
        );

        let sharp_out = emit_corner_preview(
            &CornerPreviewDesc::new(CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::Generous,
                custom_n: 4.5,
            }),
            rect,
        );
        assert!(
            !sharp_out
                .primitives
                .iter()
                .any(|p| p.prim_type() == PrimType::Stroke),
            "Sharp mode must not emit CSS reference contour"
        );

        for settings in [
            CornerSettings {
                preset: CornerPreset::XiaomiAlive,
                radius_scale: CornerRadiusScale::Standard,
                custom_n: 3.0,
            },
            CornerSettings {
                preset: CornerPreset::IosSquircle,
                radius_scale: CornerRadiusScale::Generous,
                custom_n: CORNER_N_IOS_SQUIRCLE,
            },
            CornerSettings {
                preset: CornerPreset::Custom,
                radius_scale: CornerRadiusScale::Standard,
                custom_n: CORNER_N_BEVEL,
            },
        ] {
            let out = emit_corner_preview(&CornerPreviewDesc::new(settings), rect);
            let strokes: Vec<_> = out
                .primitives
                .iter()
                .filter(|p| p.prim_type() == PrimType::Stroke)
                .collect();
            assert_eq!(
                strokes.len(),
                1,
                "settings={settings:?} must emit exactly one CSS n=2.0 reference contour"
            );
            assert!(strokes[0].is_corner_exempt());
            assert!((strokes[0].corner_n() - CORNER_N_ROUND).abs() < 1e-4);
            assert_eq!(
                strokes[0].border_token_or_tex,
                u32::from(Token::ON_SURFACE_MUTED.raw())
            );

            let hero = out
                .primitives
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY_SOFT.raw()))
                .expect("hero specimen must exist");
            assert!(
                (hero.corner_n() - settings.effective_n()).abs() < 1e-4,
                "hero specimen must encode effective_n={}",
                settings.effective_n()
            );
        }
    }

    #[test]
    fn invalid_and_degenerate_rects_return_empty_output() {
        let desc = CornerPreviewDesc::default();
        for bad_rect in [
            Rect::ZERO,
            Rect::new(0.0, 0.0, -20.0, 120.0),
            Rect::new(0.0, 0.0, 200.0, 0.0),
            Rect::new(f32::NAN, 0.0, 200.0, 120.0),
            Rect::new(0.0, 0.0, f32::INFINITY, 120.0),
        ] {
            let out = emit_corner_preview(&desc, bad_rect);
            assert!(out.primitives.is_empty());
            assert!(out.a11y.is_none());
        }
    }

    #[test]
    fn effective_size_and_hero_radius_sanitize_non_finite_inputs() {
        let desc = CornerPreviewDesc::new(CornerSettings {
            preset: CornerPreset::XiaomiAlive,
            radius_scale: CornerRadiusScale::Generous,
            custom_n: 3.0,
        })
        .with_size(f32::NAN, -10.0);

        let size = desc.effective_size();
        assert_eq!(size.x, CORNER_PREVIEW_WIDTH);
        assert_eq!(size.y, CORNER_PREVIEW_HEIGHT);

        assert_eq!(desc.effective_hero_radius(0.0), 0.0);
        assert_eq!(desc.effective_hero_radius(-5.0), 0.0);
        assert_eq!(desc.effective_hero_radius(f32::NAN), 0.0);
        assert_eq!(desc.effective_hero_radius(60.0), 30.0);
        assert_eq!(desc.effective_hero_radius(120.0), 48.0);

        let rect = preview_rect();
        assert!(desc.hero_radius_for_rect(rect) > 0.5);
        assert!(desc.shows_css_reference_for_rect(rect));
        assert_eq!(desc.hero_radius_for_rect(Rect::ZERO), 0.0);
        assert!(!desc.shows_css_reference_for_rect(Rect::ZERO));

        let high_z_out = emit_corner_preview(&desc.with_z(u16::MAX), rect);
        assert!(!high_z_out.primitives.is_empty());
    }
}
