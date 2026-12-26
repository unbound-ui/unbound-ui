
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::Rect;
use unbound_text::GlyphQuad;
use unbound_theme::{
    DateTimeFormatter, ResolvedDateTimeFormat, SecondsOverride, TimeClockPreference,
    TimeSecondsPreference, Token, WallTime, am_pm_labels, global_date_time_format,
};

use crate::primitive::{glyphs, outlined};
use crate::switch::CONTROL_LAYER;
use crate::text_input::focus_underline;
use crate::{ControlState, PointerPhase, WidgetOutput};

pub const TIME_PICKER_COLUMN_WIDTH: f32 = 64.0;
pub const TIME_PICKER_ROW_HEIGHT: f32 = 32.0;
pub const TIME_PICKER_RADIUS: f32 = 4.0;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeValue {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl TimeValue {
    #[must_use]
    pub fn new(hour: u8, minute: u8, second: u8) -> Self {
        Self {
            hour: hour.min(23),
            minute: minute.min(59),
            second: second.min(59),
        }
    }

    #[must_use]
    pub fn format_hms(self) -> String {
        format!("{:02}:{:02}:{:02}", self.hour, self.minute, self.second)
    }

    #[must_use]
    pub const fn to_wall_time(self) -> WallTime {
        WallTime {
            hour: self.hour,
            minute: self.minute,
            second: self.second,
        }
    }

    #[must_use]
    pub fn format_display(
        self,
        formatter: &DateTimeFormatter,
        seconds_override: SecondsOverride,
    ) -> String {
        formatter.format_time(self.to_wall_time(), seconds_override)
    }

    #[must_use]
    pub fn format_global(self, seconds_override: SecondsOverride) -> String {
        self.format_display(&DateTimeFormatter::from_global(), seconds_override)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimePickerState {
    pub value: TimeValue,
    pub active_column: usize,
}

#[must_use]
pub const fn time_picker_col_node(node: u64, col: usize) -> u64 {
    node.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (0x700 + col as u64)
}

impl TimePickerState {
    pub fn select_column(&mut self, col: usize) {
        self.active_column = col.min(2);
    }

    pub fn handle_wheel(&mut self, delta_y: f32) {
        if delta_y > 0.0 {
            self.step_active(1);
        } else if delta_y < 0.0 {
            self.step_active(-1);
        }
    }

    pub fn step_active(&mut self, delta: i32) {
        match self.active_column {
            0 => self.value.hour = (self.value.hour as i32 + delta).rem_euclid(24) as u8,
            1 => self.value.minute = (self.value.minute as i32 + delta).rem_euclid(60) as u8,
            _ => self.value.second = (self.value.second as i32 + delta).rem_euclid(60) as u8,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimePickerDesc {
    pub rect: Rect,
    pub value: TimeValue,
    pub active_column: usize,
    pub label: String,
    pub z: u16,
    pub clock_format: TimeClockPreference,
    pub seconds_display: TimeSecondsPreference,
}

impl TimePickerDesc {
    #[must_use]
    pub fn new(rect: Rect, value: TimeValue) -> Self {
        Self {
            rect,
            value,
            active_column: 0,
            label: "Time Picker".to_owned(),
            z: 600,
            clock_format: TimeClockPreference::System,
            seconds_display: TimeSecondsPreference::System,
        }
    }

    #[must_use]
    pub const fn with_clock_format(mut self, clock_format: TimeClockPreference) -> Self {
        self.clock_format = clock_format;
        self
    }

    #[must_use]
    pub const fn with_seconds_display(mut self, seconds_display: TimeSecondsPreference) -> Self {
        self.seconds_display = seconds_display;
        self
    }

    #[must_use]
    pub const fn effective_use_24_hour(&self, resolved: &ResolvedDateTimeFormat) -> bool {
        match self.clock_format {
            TimeClockPreference::System => resolved.use_24_hour(),
            TimeClockPreference::Hour24 => true,
            TimeClockPreference::Hour12 => false,
        }
    }

    #[must_use]
    pub const fn effective_show_seconds(&self, resolved: &ResolvedDateTimeFormat) -> bool {
        match self.seconds_display {
            TimeSecondsPreference::System => resolved.show_seconds(),
            TimeSecondsPreference::Show => true,
            TimeSecondsPreference::Hide => false,
        }
    }

    #[must_use]
    pub fn resolved_formatter(&self, base: &ResolvedDateTimeFormat) -> DateTimeFormatter {
        let mut settings = base.settings();
        if self.clock_format != TimeClockPreference::System {
            settings.clock_format = self.clock_format;
        }
        if self.seconds_display != TimeSecondsPreference::System {
            settings.seconds_display = self.seconds_display;
        }
        ResolvedDateTimeFormat::resolve(
            settings,
            base.effective_locale(),
            base.system_snapshot().clone(),
        )
        .formatter()
    }

    #[must_use]
    pub fn display_value_with(&self, resolved: &ResolvedDateTimeFormat) -> String {
        self.value.format_display(
            &self.resolved_formatter(resolved),
            SecondsOverride::FollowPreference,
        )
    }

    #[must_use]
    pub fn display_value(&self) -> String {
        self.display_value_with(&global_date_time_format())
    }

    #[must_use]
    pub fn column_labels_with(&self, resolved: &ResolvedDateTimeFormat) -> [String; 3] {
        let use_24h = self.effective_use_24_hour(resolved);
        let show_seconds = self.effective_show_seconds(resolved);

        let hour_col = if use_24h {
            format!("{:02}", self.value.hour)
        } else {
            let h12 = match self.value.hour % 12 {
                0 => 12,
                h => h,
            };
            format!("{h12:02}")
        };
        let minute_col = format!("{:02}", self.value.minute);
        let third_col = if show_seconds {
            format!("{:02}", self.value.second)
        } else if use_24h {
            "--".to_owned()
        } else {
            let (am, pm) = am_pm_labels(resolved.effective_locale());
            if self.value.hour < 12 {
                am.to_owned()
            } else {
                pm.to_owned()
            }
        };

        [hour_col, minute_col, third_col]
    }

    #[must_use]
    pub fn column_labels(&self) -> [String; 3] {
        self.column_labels_with(&global_date_time_format())
    }
}

#[must_use]
pub fn emit_time_picker(
    node: u64,
    desc: &TimePickerDesc,
    state: ControlState,
    label_glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(6 + label_glyphs.len());
    let mut payloads = Vec::with_capacity(label_glyphs.len());

    let hovered = state.phase == PointerPhase::Hovered;
    primitives.push(outlined(
        desc.rect,
        TIME_PICKER_RADIUS,
        if hovered {
            Token::CONTROL_HOVER
        } else {
            Token::CONTROL_FILL
        },
        if state.disabled {
            Token::CONTROL_DISABLED_BORDER
        } else if hovered || state.focused {
            Token::FOCUS_RING
        } else {
            Token::CONTROL_STROKE
        },
        1.0,
        0.0,
        desc.z,
    ));

    let gap = 6.0;
    let pad = 4.0;
    let slot_w = ((desc.rect.width() - pad * 2.0 - gap * 2.0) / 3.0).max(16.0);
    let slot_h = (desc.rect.height() - pad * 2.0).max(16.0);
    let col_w = TIME_PICKER_COLUMN_WIDTH.min(slot_w);
    let col_h = TIME_PICKER_ROW_HEIGHT.min(slot_h);
    let column_rect = |col: usize| {
        Rect::new(
            desc.rect.origin.x + pad + col as f32 * (slot_w + gap) + (slot_w - col_w) * 0.5,
            desc.rect.origin.y + pad + (slot_h - col_h) * 0.5,
            col_w,
            col_h,
        )
    };
    for col in 0..3 {
        let r = column_rect(col);
        let active = col == desc.active_column.min(2);
        primitives.push(outlined(
            r,
            TIME_PICKER_RADIUS,
            if active {
                Token::PRIMARY_SOFT
            } else {
                Token::SURFACE_SUNKEN
            },
            if active {
                Token::PRIMARY
            } else {
                Token::CONTROL_STROKE
            },
            1.0,
            0.0,
            desc.z + 1,
        ));
    }

    primitives.push(focus_underline(
        desc.rect,
        TIME_PICKER_RADIUS,
        desc.z + 2,
        if state.focused { 1.0 } else { 0.0 },
    ));

    let focus_visual = (state.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(desc.rect, TIME_PICKER_RADIUS));

    if !label_glyphs.is_empty() {
        glyphs(
            label_glyphs,
            Token::TEXT_PRIMARY,
            desc.z + 4,
            &mut primitives,
            &mut payloads,
        );
    }

    let hit = (!state.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), desc.rect)
            .with_cursor(CursorKind::Pointer)
    });
    let mut a11y =
        A11yNode::new(Role::SpinButton, desc.label.clone(), desc.rect).disabled(state.disabled);
    a11y.value = desc.display_value();

    let mut out = WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !state.disabled,
        focus_visual,
        ..Default::default()
    };

    if !state.disabled {
        const COL_NAMES: [&str; 3] = ["Hour", "Minute", "Second"];
        for (col, name) in COL_NAMES.iter().enumerate() {
            let r = column_rect(col);
            let key = time_picker_col_node(node, col);
            out.with_sub_control(
                key,
                HitRegion::new(key, CONTROL_LAYER, u32::from(desc.z) + 1, r)
                    .with_cursor(CursorKind::Pointer),
                A11yNode::new(Role::SpinButton, (*name).to_owned(), r).clickable(),
                true,
            );
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_picker_steps_and_wraps() {
        let mut st = TimePickerState {
            value: TimeValue::new(23, 59, 0),
            active_column: 0,
        };
        st.step_active(1);
        assert_eq!(st.value.hour, 0);
        st.active_column = 1;
        st.step_active(2);
        assert_eq!(st.value.minute, 1);
    }

    #[test]
    fn time_picker_follows_clock_and_seconds_preferences() {
        use unbound_theme::{
            DateTimeFormatSettings, DateTimeRegionPolicy, Locale, SystemDateTimeFormat,
            set_global_date_time_format,
        };

        let _guard = crate::date_picker::date_time_test_guard::GlobalDateTimeFormatGuard::acquire();
        let rect = Rect::new(0.0, 0.0, 220.0, 36.0);
        let val = TimeValue::new(14, 30, 5);

        let global_24_sec = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                clock_format: TimeClockPreference::Hour24,
                seconds_display: TimeSecondsPreference::Show,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            SystemDateTimeFormat::from_locale(Locale::EnUs),
        );
        set_global_date_time_format(global_24_sec);

        let auto_desc = TimePickerDesc::new(rect, val);
        assert_eq!(auto_desc.display_value(), "14:30:05");
        assert_eq!(auto_desc.column_labels(), ["14", "30", "05"]);

        let out = emit_time_picker(1, &auto_desc, ControlState::default(), &[]);
        assert_eq!(out.a11y.expect("a11y").value, "14:30:05");

        let hour12_hide = auto_desc
            .clone()
            .with_clock_format(TimeClockPreference::Hour12)
            .with_seconds_display(TimeSecondsPreference::Hide);
        assert_eq!(hour12_hide.display_value(), "2:30 PM");
        assert_eq!(hour12_hide.column_labels(), ["02", "30", "PM"]);

        let hour24_hide = auto_desc
            .with_clock_format(TimeClockPreference::Hour24)
            .with_seconds_display(TimeSecondsPreference::Hide);
        assert_eq!(hour24_hide.display_value(), "14:30");
        assert_eq!(hour24_hide.column_labels(), ["14", "30", "--"]);
    }
}
