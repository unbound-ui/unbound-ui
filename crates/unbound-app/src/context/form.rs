use crate::AppContext;
use crate::DataDragRequest;
use crate::WindowCommand;
use crate::date_time::CalendarDate;
use crate::date_time::DateTimeFormatSettings;
use crate::date_time::DateTimeFormatter;
use crate::date_time::DateTimeParts;
use crate::date_time::ResolvedDateTimeFormat;
use crate::date_time::SecondsOverride;
use crate::date_time::SystemDateTimeFormat;
use crate::date_time::WallTime;
use crate::date_time::set_global_date_time_format;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DropEffect;

impl AppContext {
    pub fn invalidate(&mut self) {
        self.mark_pending_dirty(crate::DirtyFlags::PAINT);
    }

    pub(crate) fn recompute_date_time_format(&mut self) -> bool {
        let app_locale = self.locale();
        let next = ResolvedDateTimeFormat::resolve(
            self.date_time_format_settings,
            app_locale,
            self.system_date_time_format.clone(),
        );
        let changed = next.fingerprint() != self.resolved_date_time_format.fingerprint();
        self.resolved_date_time_format = next.clone();
        set_global_date_time_format(next);
        changed
    }

    #[must_use]
    pub const fn date_time_format_settings(&self) -> DateTimeFormatSettings {
        self.date_time_format_settings
    }

    pub fn set_date_time_format_settings(&mut self, settings: DateTimeFormatSettings) -> bool {
        self.date_time_format_settings = settings;
        self.recompute_date_time_format()
    }

    #[must_use]
    pub const fn system_date_time_format(&self) -> &SystemDateTimeFormat {
        &self.system_date_time_format
    }

    pub fn set_system_date_time_format(&mut self, snapshot: SystemDateTimeFormat) -> bool {
        self.system_date_time_format = snapshot;
        self.recompute_date_time_format()
    }

    pub fn refresh_system_date_time_format(&mut self) -> bool {
        let snapshot = crate::date_time::probe_system_date_time_format();
        self.set_system_date_time_format(snapshot)
    }

    #[must_use]
    pub const fn resolved_date_time_format(&self) -> &ResolvedDateTimeFormat {
        &self.resolved_date_time_format
    }

    #[must_use]
    pub const fn date_time_format_fingerprint(&self) -> u64 {
        self.resolved_date_time_format.fingerprint()
    }

    #[must_use]
    pub fn date_time_formatter(&self) -> DateTimeFormatter {
        self.resolved_date_time_format.formatter()
    }

    #[must_use]
    pub fn format_date(&self, date: CalendarDate) -> String {
        self.date_time_formatter().format_date(date)
    }

    #[must_use]
    pub fn format_time(&self, time: WallTime, seconds_override: SecondsOverride) -> String {
        self.date_time_formatter()
            .format_time(time, seconds_override)
    }

    #[must_use]
    pub fn format_date_time(
        &self,
        parts: DateTimeParts,
        seconds_override: SecondsOverride,
    ) -> String {
        self.date_time_formatter()
            .format_date_time(parts, seconds_override)
    }

    #[must_use]
    pub fn format_date_range(&self, start: CalendarDate, end: CalendarDate) -> String {
        self.date_time_formatter().format_date_range(start, end)
    }

    #[must_use]
    pub fn format_unix_timestamp(
        &self,
        unix_secs: i64,
        seconds_override: SecondsOverride,
    ) -> Option<String> {
        crate::date_time::format_unix_timestamp_with(
            &self.resolved_date_time_format,
            unix_secs,
            seconds_override,
        )
    }

    #[must_use]
    pub fn format_system_time(
        &self,
        time: std::time::SystemTime,
        seconds_override: SecondsOverride,
    ) -> Option<String> {
        crate::date_time::format_system_time_with(
            &self.resolved_date_time_format,
            time,
            seconds_override,
        )
    }

    #[must_use]
    pub fn format_rfc3339_local(
        &self,
        input: &str,
        seconds_override: SecondsOverride,
    ) -> Option<String> {
        crate::date_time::format_rfc3339_local_with(
            &self.resolved_date_time_format,
            input,
            seconds_override,
        )
    }

    pub fn update_os_system_accent(&mut self, color: Option<unbound_math::Color>) {
        self.os_system_accent = color;
    }

    pub fn update_os_dark_mode(&mut self, dark: bool) {
        self.os_dark_mode = dark;
    }

    pub fn update_os_transparency_enabled(&mut self, enabled: bool) {
        self.os_transparency_enabled = enabled;
    }

    pub(crate) fn update_scale_osd_hover(&mut self, pos: Vec2) -> bool {
        let viewport = Rect::new(0.0, 0.0, self.viewport.x, self.viewport.y);
        let (inside, btn) = self.scale_osd.hit_test(viewport, pos);
        let changed = self.scale_osd.update_pointer_hover(inside, btn);
        self.scale_osd_remaining = self.scale_osd.remaining_secs();
        changed
    }

    pub fn update_data_drag(
        &mut self,
        summary: Option<DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<DropEffect>,
    ) -> bool {
        if !self.global_drag_state.is_in_app_data_drag() {
            return false;
        }
        if let Some(ref s) = summary {
            self.global_drag_state.payload = Some(s.clone());
        }
        if let Some(pos) = cursor {
            self.global_drag_state.cursor = Some([pos.x, pos.y]);
        }
        if let Some(eff) = effect {
            self.global_drag_state.effect = eff;
        }
        self.global_drag_state.generation = self.global_drag_state.generation.saturating_add(1);
        self.data_drag_requests.push(DataDragRequest::Update {
            summary,
            cursor,
            effect,
        });
        true
    }

    pub fn update_floating_policy(
        &mut self,
        id: unbound_platform::WindowId,
        policy: unbound_platform::FloatingWindowPolicy,
    ) {
        self.pending_window_commands
            .push(WindowCommand::UpdateFloatingPolicy { id, policy });
    }
}
