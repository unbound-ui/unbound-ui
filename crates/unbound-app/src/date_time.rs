//! 运行时日期与时间格式化门面、平台快照桥接及本地时区时间戳格式化 API。
//!
//! 职责边界（ADR-0130）：
//! - 桥接 `unbound-platform` 的 [`PlatformDateTimeFormat`] / [`PlatformDateTimeParts`] 与
//!   `unbound-theme` 的 [`SystemDateTimeFormat`] / [`DateTimeParts`]，保持底层兄弟 crate 互不依赖；
//! - 组合平台本地时区换算与引擎统一格式器，提供开箱即用的 [`format_unix_timestamp`]、
//!   [`format_system_time`]、[`format_rfc3339_local`] 及指定格式变体 `*_with`；
//! - 零新增第三方依赖，零磁盘 I/O（ADR-0062）。

#![forbid(unsafe_op_in_unsafe_fn)]

use std::time::{SystemTime, UNIX_EPOCH};

pub use unbound_platform::{
    PlatformDateOrder, PlatformDateTimeFormat, PlatformDateTimeParts,
    civil_date_time_from_unix_secs, parse_datetime_format_override, parse_posix_date_time_format,
    parse_posix_time_locale_env, parse_win32_date_time_format,
    system_date_time_format as platform_system_date_time_format,
};
pub use unbound_theme::{
    CalendarDate, DateComponentOrder, DateFormatPreference, DateTimeFormatSettings,
    DateTimeFormatter, DateTimeParts, DateTimeRegionPolicy, ParsedRfc3339, ResolvedDateTimeFormat,
    SecondsOverride, SystemDateTimeFormat, TimeClockPreference, TimeSecondsPreference, WallTime,
    Weekday, am_pm_labels, global_date_time_format, global_date_time_format_fingerprint,
    is_global_date_time_format_initialized, month_long_name, month_short_name, parse_iso8601_date,
    parse_rfc3339, set_global_date_time_format, weekday_long_name, weekday_short_name,
};

/// 将平台层 [`PlatformDateTimeFormat`] 无损映射为引擎层 [`SystemDateTimeFormat`]。
#[must_use]
pub fn system_date_time_format_from_platform(
    platform: &PlatformDateTimeFormat,
) -> SystemDateTimeFormat {
    let date_order = match platform.date_order {
        PlatformDateOrder::Ymd => DateComponentOrder::YearMonthDay,
        PlatformDateOrder::Mdy => DateComponentOrder::MonthDayYear,
        PlatformDateOrder::Dmy => DateComponentOrder::DayMonthYear,
    };
    let date_separator = if platform.date_separator.is_empty() {
        "-".to_owned()
    } else {
        platform.date_separator.clone()
    };

    SystemDateTimeFormat {
        locale_tag: platform.locale_tag.clone().unwrap_or_default(),
        date_order,
        date_separator,
        zero_pad_date: platform.pad_month && platform.pad_day,
        four_digit_year: platform.four_digit_year,
        short_date_pattern: platform.short_date_pattern.clone(),
        long_date_pattern: platform.long_date_pattern.clone(),
        use_24_hour: platform.use_24_hour,
        show_seconds: platform.show_seconds_by_default,
        zero_pad_hour: platform.zero_pad_hour,
    }
}

/// 探测当前操作系统原生日期时间格式并桥接为 [`SystemDateTimeFormat`]。
#[must_use]
pub fn probe_system_date_time_format() -> SystemDateTimeFormat {
    let platform = unbound_platform::system_date_time_format();
    system_date_time_format_from_platform(&platform)
}

/// 将平台层 [`PlatformDateTimeParts`] 校验并转换为引擎层 [`DateTimeParts`]。
#[must_use]
pub const fn date_time_parts_from_platform(parts: PlatformDateTimeParts) -> Option<DateTimeParts> {
    DateTimeParts::from_ymd_hms(
        parts.year,
        parts.month,
        parts.day,
        parts.hour,
        parts.minute,
        parts.second,
    )
}

/// 将引擎层 [`DateTimeParts`] 转换为平台层 [`PlatformDateTimeParts`]。
#[must_use]
pub const fn date_time_parts_to_platform(parts: DateTimeParts) -> PlatformDateTimeParts {
    PlatformDateTimeParts {
        year: parts.date.year,
        month: parts.date.month,
        day: parts.date.day,
        hour: parts.time.hour,
        minute: parts.time.minute,
        second: parts.time.second,
    }
}

/// 将 Unix 秒级时间戳（UTC）按操作系统本地时区换算为 [`DateTimeParts`]。
#[must_use]
pub fn local_date_time_from_unix_secs(unix_secs: i64) -> Option<DateTimeParts> {
    unbound_platform::local_date_time_from_unix_secs(unix_secs)
        .and_then(date_time_parts_from_platform)
}

/// 读取当前操作系统本地时区的日期与挂钟时间。
#[must_use]
pub fn current_local_date_time() -> DateTimeParts {
    date_time_parts_from_platform(unbound_platform::current_local_date_time()).unwrap_or_else(
        || {
            DateTimeParts::new(
                CalendarDate {
                    year: 1970,
                    month: 1,
                    day: 1,
                },
                WallTime {
                    hour: 0,
                    minute: 0,
                    second: 0,
                },
            )
        },
    )
}

/// 将 [`SystemTime`] 安全换算为相对 `UNIX_EPOCH` 的有符号整秒数（向下取整，绝不 panic）。
fn system_time_to_unix_secs(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_secs()).ok(),
        Err(err) => {
            let dur = err.duration();
            let mut secs = i64::try_from(dur.as_secs()).ok()?;
            if dur.subsec_nanos() > 0 {
                secs = secs.checked_add(1)?;
            }
            secs.checked_neg()
        }
    }
}

/// 使用指定的 [`ResolvedDateTimeFormat`]，按操作系统本地时区格式化 Unix 秒级时间戳。
#[must_use]
pub fn format_unix_timestamp_with(
    resolved: &ResolvedDateTimeFormat,
    unix_secs: i64,
    seconds_override: SecondsOverride,
) -> Option<String> {
    let parts = local_date_time_from_unix_secs(unix_secs)?;
    Some(
        resolved
            .formatter()
            .format_date_time(parts, seconds_override),
    )
}

/// 使用全局当前生效格式，按操作系统本地时区格式化 Unix 秒级时间戳。
#[must_use]
pub fn format_unix_timestamp(unix_secs: i64, seconds_override: SecondsOverride) -> Option<String> {
    let resolved = global_date_time_format();
    format_unix_timestamp_with(&resolved, unix_secs, seconds_override)
}

/// 使用指定的 [`ResolvedDateTimeFormat`]，按操作系统本地时区格式化 [`SystemTime`]。
#[must_use]
pub fn format_system_time_with(
    resolved: &ResolvedDateTimeFormat,
    time: SystemTime,
    seconds_override: SecondsOverride,
) -> Option<String> {
    let unix_secs = system_time_to_unix_secs(time)?;
    format_unix_timestamp_with(resolved, unix_secs, seconds_override)
}

/// 使用全局当前生效格式，按操作系统本地时区格式化 [`SystemTime`]。
#[must_use]
pub fn format_system_time(time: SystemTime, seconds_override: SecondsOverride) -> Option<String> {
    let resolved = global_date_time_format();
    format_system_time_with(&resolved, time, seconds_override)
}

/// 使用指定的 [`ResolvedDateTimeFormat`]，解析并按本地时区格式化 RFC3339 / ISO-8601 字符串。
///
/// - 若输入包含显式时区偏移（如 `Z` 或 `+08:00`），先换算至 UTC Unix 秒再转为本地时区格式化；
/// - 若输入不含时区偏移（如 `2026-12-16T14:30:05`），直接按本地壁钟时间格式化；
/// - 若输入为纯日期（`YYYY-MM-DD`），则调用 [`DateTimeFormatter::format_date`] 格式化日期部分；
/// - 畸形或非法输入返回 `None`，绝不 panic。
#[must_use]
pub fn format_rfc3339_local_with(
    resolved: &ResolvedDateTimeFormat,
    input: &str,
    seconds_override: SecondsOverride,
) -> Option<String> {
    if let Some(parsed) = parse_rfc3339(input) {
        if let Some(unix_secs) = parsed.unix_secs() {
            return format_unix_timestamp_with(resolved, unix_secs, seconds_override);
        }
        return Some(
            resolved
                .formatter()
                .format_date_time(parsed.parts, seconds_override),
        );
    }
    if let Some(date) = parse_iso8601_date(input) {
        return Some(resolved.formatter().format_date(date));
    }
    None
}

/// 使用全局当前生效格式，解析并按本地时区格式化 RFC3339 / ISO-8601 字符串。
#[must_use]
pub fn format_rfc3339_local(input: &str, seconds_override: SecondsOverride) -> Option<String> {
    let resolved = global_date_time_format();
    format_rfc3339_local_with(&resolved, input, seconds_override)
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::{ResolvedDateTimeFormat, global_date_time_format, set_global_date_time_format};

    static GLOBAL_DATE_TIME_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// 串行化修改全局日期时间格式的 RAII 守卫，离开作用域自动恢复原值。
    pub(crate) struct GlobalDateTimeFormatGuard {
        _lock: MutexGuard<'static, ()>,
        _locale_guard: crate::i18n::test_support::GlobalLocaleGuard,
        previous: ResolvedDateTimeFormat,
    }

    impl GlobalDateTimeFormatGuard {
        pub(crate) fn acquire() -> Self {
            let lock = GLOBAL_DATE_TIME_TEST_LOCK
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let locale_guard = crate::i18n::test_support::GlobalLocaleGuard::acquire();
            let previous = global_date_time_format();
            Self {
                _lock: lock,
                _locale_guard: locale_guard,
                previous,
            }
        }
    }

    impl Drop for GlobalDateTimeFormatGuard {
        fn drop(&mut self) {
            set_global_date_time_format(self.previous.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use unbound_math::Vec2;
    use unbound_theme::Locale;

    use super::test_support::GlobalDateTimeFormatGuard;
    use super::*;
    use crate::AppContext;

    #[test]
    fn platform_snapshot_bridges_order_separator_padding_year_and_hour_flags() {
        let de = parse_win32_date_time_format(
            Some("de-DE"),
            Some("dd.MM.yy"),
            Some("dddd, d. MMMM yyyy"),
            Some("H:mm:ss"),
            Some("HH:mm:ss"),
            Some("1"),
        );
        let mapped = system_date_time_format_from_platform(&de);
        assert_eq!(mapped.locale_tag, "de-DE");
        assert_eq!(mapped.date_order, DateComponentOrder::DayMonthYear);
        assert_eq!(mapped.date_separator, ".");
        assert!(mapped.zero_pad_date);
        assert!(!mapped.four_digit_year);
        assert!(mapped.use_24_hour);
        assert!(mapped.show_seconds);
        assert!(!mapped.zero_pad_hour);

        let posix =
            parse_posix_date_time_format(Some("en-US"), Some("%-m/%-d/%Y"), Some("%I:%M %p"), None);
        let mapped_posix = system_date_time_format_from_platform(&posix);
        assert_eq!(mapped_posix.date_order, DateComponentOrder::MonthDayYear);
        assert!(!mapped_posix.zero_pad_date);
        assert!(mapped_posix.four_digit_year);
        assert!(!mapped_posix.use_24_hour);
        assert!(!mapped_posix.show_seconds);
        assert!(mapped_posix.zero_pad_hour);
    }

    #[test]
    fn platform_date_time_parts_roundtrip_and_reject_invalid() {
        let platform_parts = PlatformDateTimeParts {
            year: 2026,
            month: 12,
            day: 16,
            hour: 14,
            minute: 30,
            second: 5,
        };
        let parts = date_time_parts_from_platform(platform_parts).expect("valid parts");
        assert_eq!(date_time_parts_to_platform(parts), platform_parts);

        let invalid = PlatformDateTimeParts {
            year: 2026,
            month: 2,
            day: 30,
            hour: 12,
            minute: 0,
            second: 0,
        };
        assert!(date_time_parts_from_platform(invalid).is_none());
    }

    #[test]
    fn format_unix_system_time_and_rfc3339_match_local_conversion() {
        let settings = DateTimeFormatSettings {
            region_policy: DateTimeRegionPolicy::FollowAppLanguage,
            date_format: DateFormatPreference::Iso8601,
            clock_format: TimeClockPreference::Hour24,
            seconds_display: TimeSecondsPreference::Hide,
        };
        let resolved = ResolvedDateTimeFormat::resolve(
            settings,
            Locale::EnUs,
            SystemDateTimeFormat::from_locale(Locale::EnUs),
        );

        let unix_secs: i64 = 1_765_843_200; // 2025-12-16T00:00:00Z
        let expected_local = local_date_time_from_unix_secs(unix_secs).expect("local parts");
        let expected_no_sec = resolved
            .formatter()
            .format_date_time(expected_local, SecondsOverride::FollowPreference);
        let expected_with_sec = resolved
            .formatter()
            .format_date_time(expected_local, SecondsOverride::ForceShow);

        assert_eq!(
            format_unix_timestamp_with(&resolved, unix_secs, SecondsOverride::FollowPreference),
            Some(expected_no_sec.clone())
        );
        assert_eq!(
            format_unix_timestamp_with(&resolved, unix_secs, SecondsOverride::ForceShow),
            Some(expected_with_sec.clone())
        );

        let sys_time = UNIX_EPOCH + Duration::from_secs(unix_secs as u64);
        assert_eq!(
            format_system_time_with(&resolved, sys_time, SecondsOverride::FollowPreference),
            Some(expected_no_sec.clone())
        );

        assert_eq!(
            format_rfc3339_local_with(
                &resolved,
                "2025-12-16T00:00:00Z",
                SecondsOverride::FollowPreference,
            ),
            Some(expected_no_sec.clone())
        );
        assert_eq!(
            format_rfc3339_local_with(
                &resolved,
                "2025-12-16T08:00:00+08:00",
                SecondsOverride::ForceShow,
            ),
            Some(expected_with_sec)
        );
        // 无时区偏移输入按本地壁钟时间直接格式化。
        assert_eq!(
            format_rfc3339_local_with(&resolved, "2026-12-16T09:05:07", SecondsOverride::ForceShow,),
            Some("2026-12-16 09:05:07".to_owned())
        );
        // 纯 ISO 日期仅输出日期部分。
        assert_eq!(
            format_rfc3339_local_with(&resolved, "2026-12-16", SecondsOverride::FollowPreference),
            Some("2026-12-16".to_owned())
        );
        assert!(
            format_rfc3339_local_with(&resolved, "not-a-timestamp", SecondsOverride::ForceShow)
                .is_none()
        );
    }

    #[test]
    fn free_functions_and_app_context_sync_global_format_state() {
        let _guard = GlobalDateTimeFormatGuard::acquire();

        let mut ctx = AppContext::new(Vec2::new(800.0, 600.0));
        ctx.set_locale_enum(Locale::ZhCn);
        let settings = DateTimeFormatSettings {
            region_policy: DateTimeRegionPolicy::FollowAppLanguage,
            date_format: DateFormatPreference::YmdSlash,
            clock_format: TimeClockPreference::Hour12,
            seconds_display: TimeSecondsPreference::Show,
        };
        assert!(ctx.set_date_time_format_settings(settings));
        assert_eq!(ctx.date_time_format_settings(), settings);
        assert_eq!(
            global_date_time_format_fingerprint(),
            ctx.date_time_format_fingerprint()
        );

        let date = CalendarDate::new(2026, 12, 16).expect("valid date");
        let time = WallTime::new(14, 30, 5).expect("valid time");
        assert_eq!(ctx.format_date(date), "2026/12/16");
        assert_eq!(
            ctx.format_time(time, SecondsOverride::FollowPreference),
            "下午2:30:05" // lang-ok: zh-CN date_time test assertion
        );
        assert_eq!(
            ctx.format_time(time, SecondsOverride::ForceHide),
            "下午2:30" // lang-ok: zh-CN date_time test assertion
        );
        assert_eq!(
            format_rfc3339_local("2026-12-16T14:30:05", SecondsOverride::FollowPreference),
            Some("2026/12/16 下午2:30:05".to_owned()) // lang-ok: zh-CN date_time test assertion
        );
        assert_eq!(
            ctx.format_rfc3339_local("2026-12-16T14:30:05", SecondsOverride::ForceHide),
            Some("2026/12/16 下午2:30".to_owned()) // lang-ok: zh-CN date_time test assertion
        );
    }
}
