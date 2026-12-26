
use std::f32::consts::{FRAC_PI_2, TAU};

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{HitRegion, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{DateTimeFormatter, SecondsOverride, Token, WallTime};

use crate::primitive::{arc_stroke, curve_stroke, glyphs as emit_glyphs, outlined, surface};
use crate::switch::CONTROL_LAYER;
use crate::{ControlState, PointerPhase, WidgetOutput};

const PANEL_RADIUS: f32 = 8.0;
const INNER_RADIUS: f32 = 4.0;
const PANEL_PADDING: f32 = 8.0;
const BADGE_FONT_SIZE: f32 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub struct AnalogClockDesc {
    pub rect: Rect,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub digital_label: String,
    pub label: String,
    pub z: f32,
}

impl AnalogClockDesc {
    #[must_use]
    pub fn new(rect: Rect, hour: u8, minute: u8, second: u8) -> Self {
        let h = hour % 24;
        let m = minute % 60;
        let s = second % 60;
        let digital_label = DateTimeFormatter::from_global().format_time(
            WallTime {
                hour: h,
                minute: m,
                second: s,
            },
            SecondsOverride::FollowPreference,
        );
        Self {
            rect,
            hour: h,
            minute: m,
            second: s,
            digital_label,
            label: "AnalogClock".to_owned(),
            z: 710.0,
        }
    }

    #[must_use]
    pub fn with_formatted_digital_label(
        mut self,
        formatter: &DateTimeFormatter,
        seconds_override: SecondsOverride,
    ) -> Self {
        self.digital_label = formatter.format_time(
            WallTime {
                hour: self.hour,
                minute: self.minute,
                second: self.second,
            },
            seconds_override,
        );
        self
    }

    #[must_use]
    pub fn with_digital_label(mut self, digital_label: impl Into<String>) -> Self {
        self.digital_label = digital_label.into();
        self
    }

    #[must_use]
    pub const fn with_z(mut self, z: f32) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn dial_geometry(&self) -> (Vec2, f32) {
        let inner_w = (self.rect.width() - PANEL_PADDING * 2.0).max(0.0);
        let inner_h = (self.rect.height() - PANEL_PADDING * 2.0 - 16.0).max(0.0);
        let cx = self.rect.origin.x + self.rect.width() * 0.5;
        let cy = self.rect.origin.y + PANEL_PADDING + inner_h * 0.5;
        let r = (inner_w.min(inner_h) * 0.44).max(12.0);
        (Vec2::new(cx, cy), r)
    }

    #[must_use]
    pub fn default_parity(rect: Rect) -> Self {
        Self::new(rect, 10, 10, 30).with_digital_label("10:10")
    }
}

fn z_to_u16(z: f32) -> u16 {
    z.clamp(0.0, f32::from(u16::MAX)) as u16
}

fn hand_endpoint(center: Vec2, length: f32, fraction: f32) -> [f32; 2] {
    let angle = fraction * TAU - FRAC_PI_2;
    [
        center.x + angle.cos() * length,
        center.y + angle.sin() * length,
    ]
}

#[must_use]
pub fn emit_analog_clock(node: u64, desc: &AnalogClockDesc, state: ControlState) -> WidgetOutput {
    emit_analog_clock_with_shaper(node, desc, state, |_, _, _| Vec::new())
}

#[must_use]
pub fn emit_analog_clock_with_shaper<F: FnMut(&str, Vec2, f32) -> Vec<GlyphQuad>>(
    node: u64,
    desc: &AnalogClockDesc,
    state: ControlState,
    mut shape: F,
) -> WidgetOutput {
    let base_z = z_to_u16(desc.z);
    let disabled = state.disabled;
    let hovered = !disabled && state.phase == PointerPhase::Hovered;
    let pressed = !disabled && state.phase == PointerPhase::Pressed;

    let panel_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CARD_BG
    };
    let panel_border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if state.selected {
        Token::PRIMARY
    } else if hovered || pressed {
        Token::INPUT_BORDER_HOVER
    } else {
        Token::CARD_BORDER
    };
    let dial_ring = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::OUTLINE_STRONG
    };
    let hand_primary = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let hand_accent = if disabled {
        Token::CONTROL_DISABLED_THUMB
    } else {
        Token::PRIMARY
    };
    let badge_bg = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CONTROL_FILL
    };
    let text_color = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let (center, radius) = desc.dial_geometry();
    let mut primitives = Vec::with_capacity(13);
    let mut payloads = Vec::new();

    primitives.push(outlined(
        desc.rect,
        PANEL_RADIUS,
        panel_bg,
        panel_border,
        1.0,
        0.0,
        base_z,
    ));

    let dial_z = base_z.saturating_add(1);
    let hand_z = base_z.saturating_add(2);
    let cap_z = base_z.saturating_add(3);

    arc_stroke(
        [center.x, center.y],
        radius,
        0.0,
        TAU,
        1.75,
        dial_ring,
        1.0,
        dial_z,
        &mut primitives,
        &mut payloads,
    );

    let tick_inner = (radius - 5.0).max(4.0);
    let tick_outer = (radius - 1.5).max(tick_inner);
    for quarter in 0..4 {
        let frac = quarter as f32 * 0.25;
        let p0 = hand_endpoint(center, tick_inner, frac);
        let p1 = hand_endpoint(center, tick_outer, frac);
        curve_stroke(
            p0,
            p1,
            1.25,
            dial_ring,
            dial_z,
            &mut primitives,
            &mut payloads,
        );
    }

    let hour_frac = (f32::from(desc.hour % 12) + f32::from(desc.minute) / 60.0) / 12.0;
    let min_frac = f32::from(desc.minute % 60) / 60.0;
    let sec_frac = f32::from(desc.second % 60) / 60.0;

    let hour_end = hand_endpoint(center, radius * 0.52, hour_frac);
    let min_end = hand_endpoint(center, radius * 0.74, min_frac);
    let sec_end = hand_endpoint(center, radius * 0.80, sec_frac);

    curve_stroke(
        [center.x, center.y],
        hour_end,
        2.25,
        hand_primary,
        hand_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [center.x, center.y],
        min_end,
        1.5,
        hand_primary,
        hand_z,
        &mut primitives,
        &mut payloads,
    );
    curve_stroke(
        [center.x, center.y],
        sec_end,
        1.0,
        hand_accent,
        hand_z,
        &mut primitives,
        &mut payloads,
    );

    primitives.push(surface(
        Rect::new(center.x - 2.5, center.y - 2.5, 5.0, 5.0),
        INNER_RADIUS,
        hand_accent,
        cap_z,
    ));

    let badge_w = (desc.rect.width() - PANEL_PADDING * 2.0).clamp(0.0, 48.0);
    let badge_h = 16.0_f32;
    let badge_rect = Rect::new(
        desc.rect.origin.x + (desc.rect.width() - badge_w) * 0.5,
        desc.rect.origin.y + desc.rect.height() - PANEL_PADDING - badge_h,
        badge_w,
        badge_h,
    );
    primitives.push(outlined(
        badge_rect,
        INNER_RADIUS,
        badge_bg,
        panel_border,
        1.0,
        0.0,
        dial_z,
    ));

    let label_origin = Vec2::new(
        badge_rect.origin.x + 8.0,
        badge_rect.origin.y + (badge_h - BADGE_FONT_SIZE).max(0.0) * 0.5,
    );
    let quads = shape(&desc.digital_label, label_origin, BADGE_FONT_SIZE);
    emit_glyphs(&quads, text_color, cap_z, &mut primitives, &mut payloads);

    let focus_visual = (state.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, PANEL_RADIUS));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!disabled).then(|| {
            HitRegion::new(node, CONTROL_LAYER, u32::from(base_z), desc.rect).with_shape(
                Shape::Rounded {
                    radii: [PANEL_RADIUS; 4],
                    corner_n: 2.0,
                },
            )
        }),
        a11y: Some(
            A11yNode::new(Role::Status, if desc.digital_label.trim().is_empty() { "Analog clock".to_owned() } else { desc.digital_label.clone() }, desc.rect).disabled(disabled),
        ),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use unbound_math::Rect;

    use crate::analog_clock::{emit_analog_clock, AnalogClockDesc};
    use crate::{ControlState, PointerPhase};

    #[test]
    fn default_parity_sets_ten_ten_clock_dial() {
        let desc = AnalogClockDesc::default_parity(Rect::new(0.0, 0.0, 112.0, 112.0));
        assert_eq!(desc.hour, 10);
        assert_eq!(desc.minute, 10);
        assert_eq!(desc.digital_label, "10:10");
        let (center, radius) = desc.dial_geometry();
        assert_eq!(center.x, 56.0);
        assert!(radius >= 12.0);
    }

    #[test]
    fn primitive_count_is_constant_across_24_states() {
        let desc = AnalogClockDesc::default_parity(Rect::new(0.0, 0.0, 112.0, 112.0));
        let mut counts = Vec::with_capacity(24);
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
                        counts.push(emit_analog_clock(1, &desc, state).primitives.len());
                    }
                }
            }
        }
        assert_eq!(counts.len(), 24);
        assert!(counts.windows(2).all(|w| w[0] == w[1]), "{counts:?}");
    }

    #[test]
    fn default_digital_label_follows_global_formatter() {
        use unbound_theme::{
            DateTimeFormatSettings, DateTimeRegionPolicy, Locale, ResolvedDateTimeFormat,
            SecondsOverride, SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference,
            set_global_date_time_format,
        };

        let _guard = crate::date_picker::date_time_test_guard::GlobalDateTimeFormatGuard::acquire();

        let h24_sec = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                clock_format: TimeClockPreference::Hour24,
                seconds_display: TimeSecondsPreference::Show,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            SystemDateTimeFormat::from_locale(Locale::EnUs),
        );
        set_global_date_time_format(h24_sec);
        let clock = AnalogClockDesc::new(Rect::new(0.0, 0.0, 112.0, 112.0), 14, 30, 5);
        assert_eq!(clock.digital_label, "14:30:05");

        let h12_hide = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                clock_format: TimeClockPreference::Hour12,
                seconds_display: TimeSecondsPreference::Hide,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            SystemDateTimeFormat::from_locale(Locale::EnUs),
        );
        let clock_12 =
            clock.with_formatted_digital_label(&h12_hide.formatter(), SecondsOverride::FollowPreference);
        assert_eq!(clock_12.digital_label, "2:30 PM");
    }
}
