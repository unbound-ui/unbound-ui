//! lang-allow: 中文注释与文档
//! `AppContext` 的 `form` 域方法实现。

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
use crate::date_time::format_rfc3339_local;
use crate::date_time::format_rfc3339_local_with;
use crate::date_time::format_system_time;
use crate::date_time::format_system_time_with;
use crate::date_time::format_unix_timestamp;
use crate::date_time::format_unix_timestamp_with;
use crate::date_time::probe_system_date_time_format;
use crate::date_time::set_global_date_time_format;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DropEffect;

impl AppContext {
    /// 标记当前界面需要重绘。
    pub fn invalidate(&mut self) {
        self.pending_dirty.set(true);
    }

    /// 重新解析当前生效日期时间格式并同步至全局共享格式状态，返回指纹是否发生变化。
    fn recompute_date_time_format(&mut self) -> bool {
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

    /// 获取当前日期与时间格式四维设置。
    #[must_use]
    pub const fn date_time_format_settings(&self) -> DateTimeFormatSettings {
        self.date_time_format_settings
    }

    /// 更新用户日期与时间格式四维设置并同步全局格式器；返回生效指纹是否变化。
    pub fn set_date_time_format_settings(&mut self, settings: DateTimeFormatSettings) -> bool {
        self.date_time_format_settings = settings;
        self.recompute_date_time_format()
    }

    /// 获取当前缓存的操作系统原生日期时间格式快照。
    #[must_use]
    pub const fn system_date_time_format(&self) -> &SystemDateTimeFormat {
        &self.system_date_time_format
    }

    /// 显式注入操作系统日期时间格式快照并同步全局格式器（供热刷新与确定性测试使用）；返回生效指纹是否变化。
    pub fn set_system_date_time_format(&mut self, snapshot: SystemDateTimeFormat) -> bool {
        self.system_date_time_format = snapshot;
        self.recompute_date_time_format()
    }

    /// 重新探测操作系统原生日期时间格式并刷新生效快照与全局格式器；返回生效指纹是否变化。
    pub fn refresh_system_date_time_format(&mut self) -> bool {
        let snapshot = crate::date_time::probe_system_date_time_format();
        self.set_system_date_time_format(snapshot)
    }

    /// 获取当前已解析生效的 [`ResolvedDateTimeFormat`]。
    #[must_use]
    pub const fn resolved_date_time_format(&self) -> &ResolvedDateTimeFormat {
        &self.resolved_date_time_format
    }

    /// 获取当前生效日期时间格式的确定性 64 位指纹（供 [`ViewContext`] 与 [`MemoContextStamp`] 消费）。
    #[must_use]
    pub const fn date_time_format_fingerprint(&self) -> u64 {
        self.resolved_date_time_format.fingerprint()
    }

    /// 基于当前上下文生效格式构造 [`DateTimeFormatter`]。
    #[must_use]
    pub fn date_time_formatter(&self) -> DateTimeFormatter {
        self.resolved_date_time_format.formatter()
    }

    /// 按当前上下文生效格式格式化日期。
    #[must_use]
    pub fn format_date(&self, date: CalendarDate) -> String {
        self.date_time_formatter().format_date(date)
    }

    /// 按当前上下文生效格式格式化挂钟时间。
    #[must_use]
    pub fn format_time(&self, time: WallTime, seconds_override: SecondsOverride) -> String {
        self.date_time_formatter()
            .format_time(time, seconds_override)
    }

    /// 按当前上下文生效格式格式化日期时间组合。
    #[must_use]
    pub fn format_date_time(
        &self,
        parts: DateTimeParts,
        seconds_override: SecondsOverride,
    ) -> String {
        self.date_time_formatter()
            .format_date_time(parts, seconds_override)
    }

    /// 按当前上下文生效格式格式化日期区间。
    #[must_use]
    pub fn format_date_range(&self, start: CalendarDate, end: CalendarDate) -> String {
        self.date_time_formatter().format_date_range(start, end)
    }

    /// 按当前上下文生效格式与操作系统本地时区格式化 Unix 秒级时间戳。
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

    /// 按当前上下文生效格式与操作系统本地时区格式化 [`std::time::SystemTime`]。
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

    /// 按当前上下文生效格式与操作系统本地时区解析并格式化 RFC3339 / ISO-8601 字符串。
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

    /// 由 OS 事件更新操作系统强调色内存快照。
    pub fn update_os_system_accent(&mut self, color: Option<unbound_math::Color>) {
        self.os_system_accent = color;
    }

    /// 由 OS 事件更新操作系统深色模式内存快照。
    pub fn update_os_dark_mode(&mut self, dark: bool) {
        self.os_dark_mode = dark;
    }

    /// 由 OS 事件更新操作系统透明效果开关内存快照。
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

    /// 更新当前活跃进程内数据拖拽的载荷摘要、光标位置或投放效果。
    ///
    /// 仅在进程内 `DataDrag` 活跃期间生效；未处于进程内数据拖拽时返回 `false`。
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

    /// 请求在运行期热更新指定浮窗策略（不销毁重建窗口）。
    pub fn update_floating_policy(
        &mut self,
        id: unbound_platform::WindowId,
        policy: unbound_platform::FloatingWindowPolicy,
    ) {
        self.pending_window_commands
            .push(WindowCommand::UpdateFloatingPolicy { id, policy });
    }
}
