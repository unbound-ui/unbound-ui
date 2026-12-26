
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion, KeyChord, KeyName, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::{DateTimeFormatter, Token};

use crate::date_picker::{
    CalendarSelectionMode, CalendarState, DatePickerDesc, NaiveDate, emit_calendar_view,
};
use crate::overlay::{Placement, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup};
use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::text_input::{TEXT_INPUT_LAYER, focus_underline};
use crate::{
    AlignX, AlignY, ControlState, OverlayElevationTier, PointerPhase, SurfaceChrome, TextCtx,
    UiWidget, WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};

pub const CALENDAR_DATE_PICKER_HEIGHT: f32 = 32.0;
pub const CALENDAR_DATE_PICKER_RADIUS: f32 = 4.0;
pub const CALENDAR_DATE_PICKER_FONT_SIZE: f32 = 14.0;
pub const CALENDAR_DATE_PICKER_ICON_WIDTH: f32 = 32.0;
pub const CALENDAR_DATE_PICKER_ICON_GLYPH: &str = "\u{E787}";
pub const CALENDAR_DATE_PICKER_ICON_FONT_SIZE: f32 = 12.0;
pub const CALENDAR_DATE_PICKER_PANEL_WIDTH: f32 = 280.0;
pub const CALENDAR_DATE_PICKER_PANEL_HEIGHT: f32 = 280.0;
pub const CALENDAR_DATE_PICKER_PANEL_RADIUS: f32 = 8.0;
pub const CALENDAR_DATE_PICKER_PANEL_SHADOW: f32 = 24.0;
const DEFAULT_CALENDAR_DATE: NaiveDate = NaiveDate {
    year: 2024,
    month: 3,
    day: 15,
};

#[derive(Clone, Debug, PartialEq)]
pub struct CalendarDatePickerDesc {
    pub rect: Rect,
    pub label: String,
    pub placeholder: String,
    pub disabled: bool,
    pub z: u16,
    pub radius: f32,
    pub font_size: f32,
    pub viewport: Option<Rect>,
}

impl CalendarDatePickerDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            placeholder: String::new(),
            disabled: false,
            z: 711,
            radius: CALENDAR_DATE_PICKER_RADIUS,
            font_size: CALENDAR_DATE_PICKER_FONT_SIZE,
            viewport: None,
        }
    }

    #[must_use]
    pub fn date_picker(placeholder: impl Into<String>) -> Self {
        Self::new(Rect::new(0.0, 0.0, 200.0, CALENDAR_DATE_PICKER_HEIGHT))
            .with_placeholder(placeholder)
    }

    #[must_use]
    pub fn with_z(mut self, z: u16) -> Self {
        self.z = z;
        self
    }

    #[must_use]
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }

    #[must_use]
    pub fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    #[must_use]
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_viewport(mut self, viewport: Rect) -> Self {
        self.viewport = Some(viewport);
        self
    }

    #[must_use]
    pub fn icon_rect(&self) -> Rect {
        let width = CALENDAR_DATE_PICKER_ICON_WIDTH.min(self.rect.size.x);
        Rect::new(
            self.rect.max().x - width,
            self.rect.origin.y,
            width,
            self.rect.size.y,
        )
    }

    #[must_use]
    pub fn panel_rect(&self) -> Rect {
        let vp = self.viewport.unwrap_or_else(|| {
            Rect::new(
                0.0,
                0.0,
                crate::DEFAULT_VIEWPORT
                    .0
                    .max(self.rect.max().x + CALENDAR_DATE_PICKER_PANEL_WIDTH),
                crate::DEFAULT_VIEWPORT.1.max(self.rect.max().y + 16.0),
            )
        });
        self.panel_rect_in_viewport_rect(vp)
    }

    #[must_use]
    pub fn panel_rect_in_viewport(&self, viewport_height: f32) -> Rect {
        let vp = match self.viewport {
            Some(v) => Rect::new(v.origin.x, v.origin.y, v.width(), viewport_height.max(0.0)),
            None => Rect::new(
                0.0,
                0.0,
                crate::DEFAULT_VIEWPORT
                    .0
                    .max(self.rect.max().x + CALENDAR_DATE_PICKER_PANEL_WIDTH),
                viewport_height.max(0.0),
            ),
        };
        self.panel_rect_in_viewport_rect(vp)
    }

    #[must_use]
    pub fn panel_rect_in_viewport_rect(&self, viewport: Rect) -> Rect {
        let w = self.rect.size.x.max(CALENDAR_DATE_PICKER_PANEL_WIDTH);
        let h = CALENDAR_DATE_PICKER_PANEL_HEIGHT;
        let min_size = Vec2::new(w.min(200.0), h.min(160.0));
        place_adaptive_popup(
            self.rect,
            Vec2::new(w, h),
            min_size,
            viewport,
            Placement::BottomStart,
            TOOLTIP_VIEWPORT_MARGIN,
        )
        .rect
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalendarDatePickerState {
    pub open: bool,
    pub date: Option<NaiveDate>,
    pub calendar: CalendarState,
}

impl Default for CalendarDatePickerState {
    fn default() -> Self {
        Self {
            open: false,
            date: None,
            calendar: CalendarState::new(DEFAULT_CALENDAR_DATE, CalendarSelectionMode::Single),
        }
    }
}

impl CalendarDatePickerState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_date(date: NaiveDate) -> Self {
        let mut calendar = CalendarState::new(date, CalendarSelectionMode::Single);
        calendar.selected = Some(date);
        Self {
            open: false,
            date: Some(date),
            calendar,
        }
    }

    pub fn set_date(&mut self, date: Option<NaiveDate>) {
        self.date = date;
        self.sync_calendar_to_date();
    }

    pub fn sync_calendar_to_date(&mut self) {
        self.calendar.selected = self.date;
        if let Some(date) = self.date {
            self.calendar.open(date);
        }
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.collapse();
        } else {
            self.expand();
        }
    }

    pub fn expand(&mut self) {
        if !self.open {
            self.open = true;
            self.sync_calendar_to_date();
        }
    }

    pub fn collapse(&mut self) {
        self.open = false;
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.selected_text_with(&DateTimeFormatter::from_global())
    }

    #[must_use]
    pub fn selected_text_with(&self, formatter: &DateTimeFormatter) -> String {
        self.date
            .map(|date| date.format_display(formatter))
            .unwrap_or_default()
    }

    pub fn handle_command(&mut self, id: &unbound_input::CommandId) -> bool {
        match id.as_str() {
            unbound_input::commands::builtin_commands::DROPDOWN_OPEN if !self.open => {
                self.expand();
                true
            }
            unbound_input::commands::builtin_commands::DROPDOWN_CLOSE if self.open => {
                self.collapse();
                true
            }
            _ => false,
        }
    }

    pub fn handle_key(&mut self, chord: &KeyChord) -> bool {
        if self.open {
            return match chord.key {
                KeyName::Named("Escape") => {
                    self.collapse();
                    true
                }
                _ => {
                    if self.calendar.handle_key(chord) {
                        if self.calendar.selected != self.date {
                            self.date = self.calendar.selected;
                            self.open = false;
                        }
                        true
                    } else {
                        false
                    }
                }
            };
        }
        match chord.key {
            KeyName::Named("Enter") | KeyName::Named("Space") => {
                self.expand();
                true
            }
            KeyName::Named("ArrowLeft") => {
                if let Some(date) = self.date {
                    if let Some(prev) = date.prev_day() {
                        self.set_date(Some(prev));
                        return true;
                    }
                }
                false
            }
            KeyName::Named("ArrowRight") => {
                if let Some(date) = self.date {
                    if let Some(next) = date.next_day() {
                        self.set_date(Some(next));
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
}

impl UiWidget for CalendarDatePickerDesc {
    type State = CalendarDatePickerState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::OverlayHost;

    fn initial_state(&self) -> Self::State {
        CalendarDatePickerState::new()
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let sample = if !self.placeholder.is_empty() {
            self.placeholder.as_str()
        } else {
            "2024-00-00"
        };
        let measured = text_ctx.measure_line(sample, self.font_size, 400);
        Vec2::new(
            (measured.x + 48.0).max(self.rect.width()).max(160.0),
            CALENDAR_DATE_PICKER_HEIGHT,
        )
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        let consumed = {
            if self.disabled {
                return WidgetReduceOutcome::ignored();
            }
            match event {
                WidgetInputEvent::PointerDown { pos, .. } => {
                    let mut desc = self.clone();
                    desc.rect = rect;
                    if state.open && desc.panel_rect().contains_point(*pos) {
                        let cal_desc =
                            DatePickerDesc::new(desc.panel_rect()).disabled(desc.disabled);
                        if state.calendar.handle_click(&cal_desc, *pos) {
                            if state.calendar.selected != state.date {
                                state.date = state.calendar.selected;
                                state.open = false;
                            }
                            return WidgetReduceOutcome::consumed();
                        }
                        return WidgetReduceOutcome::ignored();
                    }
                    if desc.icon_rect().contains_point(*pos) || desc.rect.contains_point(*pos) {
                        state.toggle();
                        true
                    } else {
                        false
                    }
                }
                WidgetInputEvent::Command { id, .. } => state.handle_command(id),
                WidgetInputEvent::Wheel { delta } if state.open => {
                    state.calendar.handle_wheel(delta.y)
                }
                WidgetInputEvent::KeyDown(chord)
                    if !state.open
                        && matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' ')) =>
                {
                    state.handle_key(chord)
                }
                _ => false,
            }
        };
        WidgetReduceOutcome::from_consumed(consumed)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.clone();
        desc.rect = rect;
        let text = if state.date.is_some() {
            state.selected_text()
        } else {
            desc.placeholder.clone()
        };
        let text_rect = Rect::new(
            rect.origin.x + 12.0,
            rect.origin.y,
            (rect.width() - 44.0).max(0.0),
            rect.height(),
        );
        let mut glyphs = text_ctx.shape_line(
            &text,
            text_rect,
            desc.font_size,
            400,
            AlignX::Left,
            AlignY::Middle,
        );
        if state.date.is_some() && text.is_ascii() && glyphs.len() == text.len() {
            let mut shift = 0.0_f32;
            for (ch, quad) in text.bytes().zip(glyphs.iter_mut()) {
                if ch == b'1' {
                    quad.rect.origin.x += shift + 1.0;
                    shift += 2.0;
                } else if shift > 0.0 {
                    quad.rect.origin.x += shift;
                }
            }
        }
        let icon_glyphs = text_ctx
            .shape_symbol_glyph(
                CALENDAR_DATE_PICKER_ICON_GLYPH,
                desc.icon_rect(),
                CALENDAR_DATE_PICKER_ICON_FONT_SIZE,
            )
            .unwrap_or_default();
        emit_calendar_date_picker_with_icon(
            node,
            &desc,
            state,
            control,
            &mut glyphs,
            &icon_glyphs,
            Some(text_ctx),
        )
    }
}

#[must_use]
pub const fn calendar_popup_node(node: u64) -> u64 {
    node ^ 0x4341_4C50_4F50
}

#[must_use]
pub const fn calendar_icon_node(node: u64) -> u64 {
    node ^ 0x4341_4C45_4E44
}

#[must_use]
pub fn emit_calendar_date_picker(
    node: u64,
    desc: &CalendarDatePickerDesc,
    state: &CalendarDatePickerState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    emit_calendar_date_picker_with_icon(node, desc, state, control, glyphs, &[], None)
}

#[must_use]
fn emit_calendar_date_picker_with_icon(
    node: u64,
    desc: &CalendarDatePickerDesc,
    state: &CalendarDatePickerState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
    icon_glyphs: &[GlyphQuad],
    text_ctx: Option<&mut TextCtx<'_>>,
) -> WidgetOutput {
    let rect = desc.rect;
    let z = desc.z;
    let radii = [desc.radius; 4];
    let disabled = control.disabled || desc.disabled;
    let icon = desc.icon_rect();

    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else if control.phase == PointerPhase::Hovered || state.open {
        Token::CONTROL_HOVER
    } else {
        Token::CONTROL_FILL
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    let ink = if disabled {
        Token::TEXT_DISABLED
    } else if state.date.is_some() {
        Token::TEXT_PRIMARY
    } else {
        Token::TEXT_SECONDARY
    };
    let icon_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let mut primitives = Vec::with_capacity(9 + glyphs.len() + icon_glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len() + icon_glyphs.len() + 2);
    let mut icons = Vec::new();

    primitives.push(outlined(rect, desc.radius, fill, border, 1.0, 0.0, z));
    primitives.push(focus_underline(
        rect,
        desc.radius,
        z + 1,
        if control.focused && !disabled {
            1.0
        } else {
            0.0
        },
    ));

    primitives.push(surface(
        Rect::new(
            rect.origin.x + 3.0,
            rect.max().y - 1.0,
            (rect.width() - 6.0).max(0.0),
            1.0,
        ),
        0.0,
        if !disabled && !control.focused {
            Token::CONTROL_STROKE_SECONDARY
        } else {
            Token::NONE
        },
        z + 1,
    ));

    if !icon_glyphs.is_empty() {
        emit_glyphs(icon_glyphs, icon_ink, z + 2, &mut primitives, &mut payloads);
    } else {
        let cal_src = unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Calendar);
        icons.push(
            crate::IconDrawCommand::centered(
                cal_src.clone(),
                icon,
                16.0,
                unbound_icons::IconRenderOptions::new(icon_ink)
                    .with_disabled(disabled)
                    .with_z(z + 2),
            )
            .with_motion_slot(crate::shell::icon_motion_action(
                0,
                &cal_src,
                None,
                unbound_anim::EnterDelayToken::Micro,
                disabled,
                state.open,
                unbound_anim::IconMotionOverride::Default,
            )),
        );
    }

    emit_glyphs(glyphs, ink, z + 2, &mut primitives, &mut payloads);
    let focus_visual = (control.focus_visible && !disabled)
        .then(|| crate::FocusVisualSpec::standard(rect, desc.radius));

    let panel_rect = state.open.then(|| desc.panel_rect());

    let hit = (!disabled).then(|| {
        HitRegion::new(node, TEXT_INPUT_LAYER, u32::from(z), rect)
            .with_shape(Shape::Rounded {
                radii,
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });

    let mut a11y = A11yNode::new(
        Role::ComboBox,
        if desc.label.is_empty() {
            desc.placeholder.clone()
        } else {
            desc.label.clone()
        },
        rect,
    )
    .clickable()
    .disabled(disabled)
    .expanded(state.open);
    a11y.value = state.selected_text();

    let mut out = WidgetOutput {
        primitives,
        payloads,
        icons,
        hit,
        a11y: Some(a11y),
        focusable: !disabled,
        focus_visual,
        ..Default::default()
    };
    if out.focusable {
        out.push_focus_node(
            unbound_input::FocusNode::new(unbound_input::FocusId::new(node))
                .with_shortcut_context(unbound_input::commands::builtin_contexts::DROPDOWN),
        );
    }

    if !disabled {
        let key = calendar_icon_node(node);
        out.with_sub_control(
            key,
            HitRegion::new(key, TEXT_INPUT_LAYER, u32::from(z) + 1, icon)
                .with_cursor(CursorKind::Pointer),
            A11yNode::new(
                Role::Button,
                if state.open {
                    "Close calendar"
                } else {
                    "Open calendar"
                },
                icon,
            )
            .clickable()
            .expanded(state.open),
            true,
        );
    }

    if let Some(panel) = panel_rect {
        let popup_key = calendar_popup_node(node);
        let chrome = SurfaceChrome::overlay(panel, 0)
            .with_node(popup_key)
            .with_radius(CALENDAR_DATE_PICKER_PANEL_RADIUS)
            .with_elevation(OverlayElevationTier::Flyout);
        let overlay = if let Some(ctx) = text_ctx {
            let cal_desc = DatePickerDesc::new(panel)
                .with_label("CalendarDatePicker flyout")
                .with_z(0)
                .disabled(disabled);
            let cal_out = emit_calendar_view(
                popup_key,
                &cal_desc,
                &state.calendar,
                ControlState {
                    disabled,
                    ..ControlState::default()
                },
                ctx,
            );
            crate::OverlaySurface::from_widget_output(
                popup_key,
                crate::overlay::OverlayKind::Popover,
                panel,
                cal_out,
            )
            .with_surface_chrome(chrome)
        } else {
            crate::OverlaySurface::popover(popup_key, panel).with_surface_chrome(chrome)
        };
        out.overlays.push(overlay);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_gpu::data::PrimType;

    fn desc() -> CalendarDatePickerDesc {
        CalendarDatePickerDesc::new(Rect::new(0.0, 0.0, 220.0, CALENDAR_DATE_PICKER_HEIGHT))
            .with_placeholder("Select a date")
    }

    fn date() -> NaiveDate {
        NaiveDate::new(2024, 3, 15).expect("valid date")
    }

    #[test]
    fn the_picker_starts_collapsed() {
        let state = CalendarDatePickerState::new();
        assert!(!state.open);
        assert_eq!(state.selected_text(), "");
    }

    #[test]
    fn clicking_the_trigger_expands_the_panel_shell() {
        let mut state = CalendarDatePickerState::with_date(date());
        let collapsed =
            emit_calendar_date_picker(1, &desc(), &state, ControlState::default(), &mut []);
        assert!(collapsed.overlays.is_empty());
        state.toggle();
        let expanded =
            emit_calendar_date_picker(1, &desc(), &state, ControlState::default(), &mut []);
        assert_eq!(expanded.overlays.len(), 1);
        let chrome = expanded.overlays[0]
            .surface_chrome
            .expect("expanded CalendarDatePicker must attach SurfaceChrome::overlay");
        assert_eq!(chrome.role, crate::SurfaceRole::Overlay);
        assert_eq!(chrome.corner_radii, [8.0; 4]);
        assert_eq!(
            chrome.elevation_shadow,
            OverlayElevationTier::Flyout.shadow_radius()
        );
        assert_eq!(
            chrome
                .resolve(crate::SurfaceContext {
                    style: crate::SurfaceStyle::Flat,
                    ..crate::SurfaceContext::default()
                })
                .primitives[0]
                .shadow_blur,
            0
        );
        assert_eq!(expanded.a11y.expect("reachable").expanded, Some(true));
        assert_eq!(expanded.sub_a11y[0].1.label, "Close calendar");
        state.collapse();
        assert!(!state.open);
    }

    #[test]
    fn the_a11y_value_reports_the_selected_formatted_date() {
        use unbound_theme::{
            DateFormatPreference, DateTimeFormatSettings, DateTimeRegionPolicy, Locale,
            ResolvedDateTimeFormat, SystemDateTimeFormat, set_global_date_time_format,
        };

        let _guard = crate::date_picker::date_time_test_guard::GlobalDateTimeFormatGuard::acquire();
        let iso_resolved = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                date_format: DateFormatPreference::Iso8601,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            SystemDateTimeFormat::from_locale(Locale::EnUs),
        );
        set_global_date_time_format(iso_resolved);

        let state = CalendarDatePickerState::with_date(date());
        let out = emit_calendar_date_picker(1, &desc(), &state, ControlState::default(), &mut []);
        assert_eq!(out.a11y.expect("reachable").value, "2024-03-15");
        assert_eq!(out.sub_hits.len(), 1);
        assert_eq!(out.sub_hits[0].node, calendar_icon_node(1));

        let dmy_resolved = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                date_format: DateFormatPreference::DmyDot,
                ..DateTimeFormatSettings::default()
            },
            Locale::DeDe,
            SystemDateTimeFormat::from_locale(Locale::DeDe),
        );
        assert_eq!(
            state.selected_text_with(&dmy_resolved.formatter()),
            "15.03.2024"
        );
        set_global_date_time_format(dmy_resolved);
        let out_dmy =
            emit_calendar_date_picker(1, &desc(), &state, ControlState::default(), &mut []);
        assert_eq!(out_dmy.a11y.expect("reachable").value, "15.03.2024");
    }

    #[test]
    fn hover_changes_the_field() {
        let idle = emit_calendar_date_picker(
            1,
            &desc(),
            &CalendarDatePickerState::new(),
            ControlState::default(),
            &mut [],
        );
        let hovered = emit_calendar_date_picker(
            1,
            &desc(),
            &CalendarDatePickerState::new(),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &mut [],
        );
        assert_ne!(idle.primitives, hovered.primitives);
    }

    #[test]
    fn the_primitive_count_is_constant_across_states() {
        let state = CalendarDatePickerState::new();
        let mut counts = Vec::new();
        for phase in [
            PointerPhase::Idle,
            PointerPhase::Hovered,
            PointerPhase::Pressed,
        ] {
            for focused in [false, true] {
                for disabled in [false, true] {
                    for selected in [false, true] {
                        let control = ControlState {
                            phase,
                            focused,
                            focus_visible: focused,
                            disabled,
                            selected,
                        };
                        counts.push(
                            emit_calendar_date_picker(1, &desc(), &state, control, &mut [])
                                .primitives
                                .len(),
                        );
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn replacing_wireframe_icon_keeps_all_glyph_payload_indices_in_bounds() {
        let mut engine = unbound_text::TextEngine::new();
        let mut cache = unbound_text::GlyphCache::new();
        let mut text_ctx = TextCtx {
            engine: &mut engine,
            cache: &mut cache,
            atlas_clock: 1,
            raster_scale: 1.0,
            caret_blink_visible: true,
        };
        let rect = Rect::new(16.0, 16.0, 200.0, CALENDAR_DATE_PICKER_HEIGHT);
        let d = CalendarDatePickerDesc::new(rect).with_placeholder("Select a date");
        let s = CalendarDatePickerState::with_date(date());
        let out = d.emit_laid_out(1, rect, ControlState::default(), &s, &mut text_ctx);
        for prim in &out.primitives {
            let pt = prim.prim_type_and_flags & 0xFF;
            if pt == PrimType::Glyph as u32 || pt == PrimType::GlyphColor as u32 {
                assert!(
                    (prim.extra_payload_idx as usize) < out.payloads.len(),
                    "glyph extra_payload_idx {} out of bounds (payloads len {})",
                    prim.extra_payload_idx,
                    out.payloads.len()
                );
            }
        }
    }

    #[test]
    fn flyout_calendar_navigation_and_drill_up_persist_across_events() {
        use crate::date_picker::{CalendarDisplayMode, YearMonth};

        let d = desc();
        let mut state = CalendarDatePickerState::with_date(date());

        let opened = d
            .reduce(
                &mut state,
                d.rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: d.icon_rect().center(),
                    click_count: 1,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default(),
            )
            .is_consumed();
        assert!(opened);
        assert!(state.open);
        assert_eq!(
            state.calendar.view,
            YearMonth {
                year: 2024,
                month: 3
            }
        );

        let cal_desc = DatePickerDesc::new(d.panel_rect());
        let paged = d
            .reduce(
                &mut state,
                d.rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: cal_desc.next_rect().center(),
                    click_count: 1,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default(),
            )
            .is_consumed();
        assert!(paged);
        assert!(state.open);
        assert_eq!(
            state.calendar.view,
            YearMonth {
                year: 2024,
                month: 4
            }
        );

        let paged_again = d
            .reduce(
                &mut state,
                d.rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: cal_desc.next_rect().center(),
                    click_count: 1,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default(),
            )
            .is_consumed();
        assert!(paged_again);
        assert!(state.open);
        assert_eq!(
            state.calendar.view,
            YearMonth {
                year: 2024,
                month: 5
            }
        );

        let drilled = d
            .reduce(
                &mut state,
                d.rect,
                &WidgetInputEvent::PointerDown {
                    button: unbound_input::PointerButton::Left,
                    pos: cal_desc.header_title_rect().center(),
                    click_count: 1,
                    shift: false,
                },
                &crate::WidgetReduceCtx::default(),
            )
            .is_consumed();
        assert!(drilled);
        assert!(state.open);
        assert_eq!(state.calendar.display_mode, CalendarDisplayMode::Year);
    }

    #[test]
    fn single_primitive_background_carries_fill_and_border_and_keeps_z_order() {
        let d = desc();
        let out = emit_calendar_date_picker(
            1,
            &d,
            &CalendarDatePickerState::new(),
            ControlState::default(),
            &mut [],
        );
        assert_eq!(out.primitives.len(), 3);
        let bg = &out.primitives[0];
        assert_eq!(bg.local_pos, [d.rect.origin.x, d.rect.origin.y]);
        assert_eq!(bg.size, [d.rect.size.x, d.rect.size.y]);
        assert_eq!(bg.radii(), [d.radius; 4]);
        assert_eq!(bg.fill_token_or_uv, u32::from(Token::CONTROL_FILL.raw()));
        assert_eq!(
            bg.border_token_or_tex,
            u32::from(Token::CONTROL_STROKE.raw())
        );
        assert_eq!(bg.border_width(), 1.0);
        assert_eq!(bg.depth_u16(), d.z);
        assert_eq!(out.primitives[1].depth_u16(), d.z + 1);
        assert_eq!(out.primitives[2].depth_u16(), d.z + 1);
        assert_eq!(out.icons.len(), 1);
        assert_eq!(out.icons[0].options.z, d.z + 2);
    }
}
