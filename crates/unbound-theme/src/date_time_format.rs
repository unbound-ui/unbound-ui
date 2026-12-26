// lang-allow: 多语种日期时间格式本地化月名、星期名与上午下午标签

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::Locale;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateTimeRegionPolicy {
    #[default]
    FollowSystem,
    FollowAppLanguage,
}

impl DateTimeRegionPolicy {
    pub const ALL: [Self; 2] = [Self::FollowSystem, Self::FollowAppLanguage];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::FollowSystem => 0,
            Self::FollowAppLanguage => 1,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::FollowAppLanguage,
            _ => Self::FollowSystem,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateFormatPreference {
    #[default]
    System,
    Iso8601,
    YmdSlash,
    YmdDot,
    MdySlash,
    DmySlash,
    DmyDot,
    DmyDash,
    LocalizedShort,
    LocalizedMedium,
    LocalizedLong,
}

impl DateFormatPreference {
    pub const ALL: [Self; 11] = [
        Self::System,
        Self::Iso8601,
        Self::YmdSlash,
        Self::YmdDot,
        Self::MdySlash,
        Self::DmySlash,
        Self::DmyDot,
        Self::DmyDash,
        Self::LocalizedShort,
        Self::LocalizedMedium,
        Self::LocalizedLong,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Iso8601 => 1,
            Self::YmdSlash => 2,
            Self::YmdDot => 3,
            Self::MdySlash => 4,
            Self::DmySlash => 5,
            Self::DmyDot => 6,
            Self::DmyDash => 7,
            Self::LocalizedShort => 8,
            Self::LocalizedMedium => 9,
            Self::LocalizedLong => 10,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Iso8601,
            2 => Self::YmdSlash,
            3 => Self::YmdDot,
            4 => Self::MdySlash,
            5 => Self::DmySlash,
            6 => Self::DmyDot,
            7 => Self::DmyDash,
            8 => Self::LocalizedShort,
            9 => Self::LocalizedMedium,
            10 => Self::LocalizedLong,
            _ => Self::System,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeClockPreference {
    #[default]
    System,
    Hour24,
    Hour12,
}

impl TimeClockPreference {
    pub const ALL: [Self; 3] = [Self::System, Self::Hour24, Self::Hour12];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Hour24 => 1,
            Self::Hour12 => 2,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Hour24,
            2 => Self::Hour12,
            _ => Self::System,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeSecondsPreference {
    #[default]
    System,
    Show,
    Hide,
}

impl TimeSecondsPreference {
    pub const ALL: [Self; 3] = [Self::System, Self::Show, Self::Hide];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Show => 1,
            Self::Hide => 2,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Show,
            2 => Self::Hide,
            _ => Self::System,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SecondsOverride {
    #[default]
    FollowPreference,
    ForceShow,
    ForceHide,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct DateTimeFormatSettings {
    pub region_policy: DateTimeRegionPolicy,
    pub date_format: DateFormatPreference,
    pub clock_format: TimeClockPreference,
    pub seconds_display: TimeSecondsPreference,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateComponentOrder {
    #[default]
    YearMonthDay,
    MonthDayYear,
    DayMonthYear,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SystemDateTimeFormat {
    pub locale_tag: String,
    pub date_order: DateComponentOrder,
    pub date_separator: String,
    pub zero_pad_date: bool,
    pub four_digit_year: bool,
    pub short_date_pattern: Option<String>,
    pub long_date_pattern: Option<String>,
    pub use_24_hour: bool,
    pub show_seconds: bool,
    pub zero_pad_hour: bool,
}

impl Default for SystemDateTimeFormat {
    fn default() -> Self {
        Self::from_locale(Locale::EnUs)
    }
}

impl SystemDateTimeFormat {
    #[must_use]
    pub fn from_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::MonthDayYear,
                date_separator: "/".to_owned(),
                zero_pad_date: false,
                four_digit_year: true,
                short_date_pattern: Some("M/d/yyyy".to_owned()),
                long_date_pattern: Some("dddd, MMMM d, yyyy".to_owned()),
                use_24_hour: false,
                show_seconds: false,
                zero_pad_hour: false,
            },
            Locale::ZhCn => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::YearMonthDay,
                date_separator: "/".to_owned(),
                zero_pad_date: false,
                four_digit_year: true,
                short_date_pattern: Some("yyyy/M/d".to_owned()),
                long_date_pattern: Some("yyyy年M月d日 dddd".to_owned()),
                use_24_hour: true,
                show_seconds: false,
                zero_pad_hour: true,
            },
            Locale::ZhTw => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::YearMonthDay,
                date_separator: "/".to_owned(),
                zero_pad_date: false,
                four_digit_year: true,
                short_date_pattern: Some("yyyy/M/d".to_owned()),
                long_date_pattern: Some("yyyy年M月d日 dddd".to_owned()),
                use_24_hour: false,
                show_seconds: false,
                zero_pad_hour: false,
            },
            Locale::JaJp => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::YearMonthDay,
                date_separator: "/".to_owned(),
                zero_pad_date: true,
                four_digit_year: true,
                short_date_pattern: Some("yyyy/MM/dd".to_owned()),
                long_date_pattern: Some("yyyy年M月d日 dddd".to_owned()),
                use_24_hour: true,
                show_seconds: false,
                zero_pad_hour: true,
            },
            Locale::KoKr => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::YearMonthDay,
                date_separator: "-".to_owned(),
                zero_pad_date: true,
                four_digit_year: true,
                short_date_pattern: Some("yyyy-MM-dd".to_owned()),
                long_date_pattern: Some("yyyy년 M월 d일 dddd".to_owned()),
                use_24_hour: false,
                show_seconds: false,
                zero_pad_hour: false,
            },
            Locale::DeDe => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::DayMonthYear,
                date_separator: ".".to_owned(),
                zero_pad_date: true,
                four_digit_year: true,
                short_date_pattern: Some("dd.MM.yyyy".to_owned()),
                long_date_pattern: Some("dddd, d. MMMM yyyy".to_owned()),
                use_24_hour: true,
                show_seconds: false,
                zero_pad_hour: true,
            },
            Locale::FrFr => Self {
                locale_tag: locale.tag().to_owned(),
                date_order: DateComponentOrder::DayMonthYear,
                date_separator: "/".to_owned(),
                zero_pad_date: true,
                four_digit_year: true,
                short_date_pattern: Some("dd/MM/yyyy".to_owned()),
                long_date_pattern: Some("dddd d MMMM yyyy".to_owned()),
                use_24_hour: true,
                show_seconds: false,
                zero_pad_hour: true,
            },
        }
    }

    #[must_use]
    pub fn resolved_locale(&self) -> Locale {
        Locale::from_tag(&self.locale_tag)
    }

    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hasher.write_str(&self.locale_tag);
        hasher.write_u8(match self.date_order {
            DateComponentOrder::YearMonthDay => 0,
            DateComponentOrder::MonthDayYear => 1,
            DateComponentOrder::DayMonthYear => 2,
        });
        hasher.write_str(&self.date_separator);
        hasher.write_bool(self.zero_pad_date);
        hasher.write_bool(self.four_digit_year);
        hasher.write_opt_str(self.short_date_pattern.as_deref());
        hasher.write_opt_str(self.long_date_pattern.as_deref());
        hasher.write_bool(self.use_24_hour);
        hasher.write_bool(self.show_seconds);
        hasher.write_bool(self.zero_pad_hour);
        hasher.finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDateTimeFormat {
    settings: DateTimeFormatSettings,
    effective_locale: Locale,
    baseline: SystemDateTimeFormat,
    system_snapshot: SystemDateTimeFormat,
    use_24_hour: bool,
    zero_pad_hour: bool,
    show_seconds: bool,
    fingerprint: u64,
}

impl Default for ResolvedDateTimeFormat {
    fn default() -> Self {
        let system = SystemDateTimeFormat::default();
        Self::resolve(DateTimeFormatSettings::default(), Locale::EnUs, system)
    }
}

impl ResolvedDateTimeFormat {
    #[must_use]
    pub fn resolve(
        settings: DateTimeFormatSettings,
        app_locale: Locale,
        system_snapshot: SystemDateTimeFormat,
    ) -> Self {
        let (effective_locale, baseline) = match settings.region_policy {
            DateTimeRegionPolicy::FollowSystem => {
                (system_snapshot.resolved_locale(), system_snapshot.clone())
            }
            DateTimeRegionPolicy::FollowAppLanguage => {
                (app_locale, SystemDateTimeFormat::from_locale(app_locale))
            }
        };

        let (use_24_hour, zero_pad_hour) = match settings.clock_format {
            TimeClockPreference::System => (baseline.use_24_hour, baseline.zero_pad_hour),
            TimeClockPreference::Hour24 => (true, true),
            TimeClockPreference::Hour12 => (false, false),
        };

        let show_seconds = match settings.seconds_display {
            TimeSecondsPreference::System => baseline.show_seconds,
            TimeSecondsPreference::Show => true,
            TimeSecondsPreference::Hide => false,
        };

        let fingerprint = compute_resolved_fingerprint(
            settings,
            effective_locale,
            use_24_hour,
            zero_pad_hour,
            show_seconds,
            &baseline,
            &system_snapshot,
        );

        Self {
            settings,
            effective_locale,
            baseline,
            system_snapshot,
            use_24_hour,
            zero_pad_hour,
            show_seconds,
            fingerprint,
        }
    }

    #[must_use]
    pub fn from_locale(locale: Locale) -> Self {
        let settings = DateTimeFormatSettings {
            region_policy: DateTimeRegionPolicy::FollowAppLanguage,
            ..DateTimeFormatSettings::default()
        };
        Self::resolve(settings, locale, SystemDateTimeFormat::from_locale(locale))
    }

    #[must_use]
    pub const fn settings(&self) -> DateTimeFormatSettings {
        self.settings
    }

    #[must_use]
    pub const fn effective_locale(&self) -> Locale {
        self.effective_locale
    }

    #[must_use]
    pub const fn system_snapshot(&self) -> &SystemDateTimeFormat {
        &self.system_snapshot
    }

    #[must_use]
    pub const fn baseline_snapshot(&self) -> &SystemDateTimeFormat {
        &self.baseline
    }

    #[must_use]
    pub const fn use_24_hour(&self) -> bool {
        self.use_24_hour
    }

    #[must_use]
    pub const fn zero_pad_hour(&self) -> bool {
        self.zero_pad_hour
    }

    #[must_use]
    pub const fn show_seconds(&self) -> bool {
        self.show_seconds
    }

    #[must_use]
    pub const fn effective_show_seconds(&self, seconds_override: SecondsOverride) -> bool {
        match seconds_override {
            SecondsOverride::FollowPreference => self.show_seconds,
            SecondsOverride::ForceShow => true,
            SecondsOverride::ForceHide => false,
        }
    }

    #[must_use]
    pub const fn date_order(&self) -> DateComponentOrder {
        match self.settings.date_format {
            DateFormatPreference::Iso8601
            | DateFormatPreference::YmdSlash
            | DateFormatPreference::YmdDot => DateComponentOrder::YearMonthDay,
            DateFormatPreference::MdySlash => DateComponentOrder::MonthDayYear,
            DateFormatPreference::DmySlash
            | DateFormatPreference::DmyDot
            | DateFormatPreference::DmyDash => DateComponentOrder::DayMonthYear,
            DateFormatPreference::LocalizedShort
            | DateFormatPreference::LocalizedMedium
            | DateFormatPreference::LocalizedLong => {
                locale_default_date_order(self.effective_locale)
            }
            DateFormatPreference::System => self.baseline.date_order,
        }
    }

    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    #[must_use]
    pub fn formatter(&self) -> DateTimeFormatter {
        DateTimeFormatter::new(self.clone())
    }
}

#[must_use]
const fn locale_default_date_order(locale: Locale) -> DateComponentOrder {
    match locale {
        Locale::EnUs => DateComponentOrder::MonthDayYear,
        Locale::ZhCn | Locale::ZhTw | Locale::JaJp | Locale::KoKr => {
            DateComponentOrder::YearMonthDay
        }
        Locale::DeDe | Locale::FrFr => DateComponentOrder::DayMonthYear,
    }
}

struct Fnv1a64 {
    state: u64,
}

impl Fnv1a64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    const fn new() -> Self {
        Self {
            state: Self::OFFSET_BASIS,
        }
    }

    fn write_u8(&mut self, byte: u8) {
        self.state ^= u64::from(byte);
        self.state = self.state.wrapping_mul(Self::PRIME);
    }

    fn write_bool(&mut self, value: bool) {
        self.write_u8(u8::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        for byte in value.to_le_bytes() {
            self.write_u8(byte);
        }
    }

    fn write_str(&mut self, text: &str) {
        self.write_u64(text.len() as u64);
        for &byte in text.as_bytes() {
            self.write_u8(byte);
        }
    }

    fn write_opt_str(&mut self, text: Option<&str>) {
        match text {
            Some(value) => {
                self.write_u8(1);
                self.write_str(value);
            }
            None => self.write_u8(0),
        }
    }

    const fn finish(self) -> u64 {
        self.state
    }
}

fn compute_resolved_fingerprint(
    settings: DateTimeFormatSettings,
    effective_locale: Locale,
    use_24_hour: bool,
    zero_pad_hour: bool,
    show_seconds: bool,
    baseline: &SystemDateTimeFormat,
    system_snapshot: &SystemDateTimeFormat,
) -> u64 {
    let mut hasher = Fnv1a64::new();
    hasher.write_u8(settings.region_policy.index() as u8);
    hasher.write_u8(settings.date_format.index() as u8);
    hasher.write_u8(settings.clock_format.index() as u8);
    hasher.write_u8(settings.seconds_display.index() as u8);
    hasher.write_u8(effective_locale.index() as u8);
    hasher.write_bool(use_24_hour);
    hasher.write_bool(zero_pad_hour);
    hasher.write_bool(show_seconds);
    hasher.write_u64(baseline.fingerprint());
    hasher.write_u64(system_snapshot.fingerprint());
    hasher.finish()
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Weekday {
    Sunday = 0,
    Monday = 1,
    Tuesday = 2,
    Wednesday = 3,
    Thursday = 4,
    Friday = 5,
    Saturday = 6,
}

impl Weekday {
    pub const ALL: [Self; 7] = [
        Self::Sunday,
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
    ];

    #[must_use]
    pub const fn index_sun0(self) -> usize {
        self as usize
    }

    #[must_use]
    pub const fn from_sun0(index: u8) -> Self {
        match index % 7 {
            0 => Self::Sunday,
            1 => Self::Monday,
            2 => Self::Tuesday,
            3 => Self::Wednesday,
            4 => Self::Thursday,
            5 => Self::Friday,
            _ => Self::Saturday,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CalendarDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl CalendarDate {
    #[must_use]
    pub const fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        let candidate = Self { year, month, day };
        if candidate.is_valid() {
            Some(candidate)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn is_leap_year(year: i32) -> bool {
        (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
    }

    #[must_use]
    pub const fn days_in_month(year: i32, month: u8) -> u8 {
        match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => {
                if Self::is_leap_year(year) {
                    29
                } else {
                    28
                }
            }
            _ => 0,
        }
    }

    #[must_use]
    pub const fn is_valid(self) -> bool {
        let max_day = Self::days_in_month(self.year, self.month);
        max_day > 0 && self.day >= 1 && self.day <= max_day
    }

    #[must_use]
    pub const fn days_since_unix_epoch(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    #[must_use]
    pub const fn weekday(self) -> Weekday {
        let days = self.days_since_unix_epoch();
        let sun0 = (days + 4).rem_euclid(7) as u8;
        Weekday::from_sun0(sun0)
    }
}

#[must_use]
const fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WallTime {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl WallTime {
    #[must_use]
    pub const fn new(hour: u8, minute: u8, second: u8) -> Option<Self> {
        let candidate = Self {
            hour,
            minute,
            second,
        };
        if candidate.is_valid() {
            Some(candidate)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.hour <= 23 && self.minute <= 59 && self.second <= 59
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DateTimeParts {
    pub date: CalendarDate,
    pub time: WallTime,
}

impl DateTimeParts {
    #[must_use]
    pub const fn new(date: CalendarDate, time: WallTime) -> Self {
        Self { date, time }
    }

    #[must_use]
    pub const fn from_ymd_hms(
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    ) -> Option<Self> {
        let Some(date) = CalendarDate::new(year, month, day) else {
            return None;
        };
        let Some(time) = WallTime::new(hour, minute, second) else {
            return None;
        };
        Some(Self { date, time })
    }

    #[must_use]
    pub const fn to_unix_secs_utc(self) -> i64 {
        self.date.days_since_unix_epoch() * 86_400
            + self.time.hour as i64 * 3_600
            + self.time.minute as i64 * 60
            + self.time.second as i64
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParsedRfc3339 {
    pub parts: DateTimeParts,
    pub offset_secs: Option<i32>,
}

impl ParsedRfc3339 {
    #[must_use]
    pub const fn unix_secs(self) -> Option<i64> {
        let Some(offset) = self.offset_secs else {
            return None;
        };
        Some(self.parts.to_unix_secs_utc() - offset as i64)
    }
}

struct ByteCursor<'a> {
    rem: &'a [u8],
}

impl<'a> ByteCursor<'a> {
    const fn new(input: &'a str) -> Self {
        Self {
            rem: input.as_bytes(),
        }
    }

    const fn is_empty(&self) -> bool {
        self.rem.is_empty()
    }

    fn peek(&self) -> Option<u8> {
        self.rem.first().copied()
    }

    fn next_byte(&mut self) -> Option<u8> {
        let (&first, rest) = self.rem.split_first()?;
        self.rem = rest;
        Some(first)
    }

    fn expect_byte(&mut self, expected: u8) -> Option<()> {
        if self.next_byte()? == expected {
            Some(())
        } else {
            None
        }
    }

    fn take_digits_u32(&mut self, count: usize) -> Option<u32> {
        let mut value: u32 = 0;
        for _ in 0..count {
            let byte = self.next_byte()?;
            if !byte.is_ascii_digit() {
                return None;
            }
            value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
        }
        Some(value)
    }
}

fn parse_date_from_cursor(cursor: &mut ByteCursor<'_>) -> Option<CalendarDate> {
    let year = cursor.take_digits_u32(4)? as i32;
    cursor.expect_byte(b'-')?;
    let month = cursor.take_digits_u32(2)? as u8;
    cursor.expect_byte(b'-')?;
    let day = cursor.take_digits_u32(2)? as u8;
    CalendarDate::new(year, month, day)
}

#[must_use]
pub fn parse_iso8601_date(input: &str) -> Option<CalendarDate> {
    let mut cursor = ByteCursor::new(input.trim());
    let date = parse_date_from_cursor(&mut cursor)?;
    if cursor.is_empty() { Some(date) } else { None }
}

#[must_use]
pub fn parse_rfc3339(input: &str) -> Option<ParsedRfc3339> {
    let mut cursor = ByteCursor::new(input.trim());
    let date = parse_date_from_cursor(&mut cursor)?;

    let sep = cursor.next_byte()?;
    if !matches!(sep, b'T' | b't' | b' ') {
        return None;
    }

    let hour = cursor.take_digits_u32(2)? as u8;
    cursor.expect_byte(b':')?;
    let minute = cursor.take_digits_u32(2)? as u8;

    let second = if cursor.peek() == Some(b':') {
        let _ = cursor.next_byte();
        cursor.take_digits_u32(2)? as u8
    } else {
        0
    };

    let time = WallTime::new(hour, minute, second)?;

    if cursor.peek() == Some(b'.') {
        let _ = cursor.next_byte();
        let mut frac_digits = 0usize;
        while let Some(b) = cursor.peek() {
            if b.is_ascii_digit() {
                let _ = cursor.next_byte();
                frac_digits += 1;
            } else {
                break;
            }
        }
        if frac_digits == 0 {
            return None;
        }
    }

    let offset_secs = match cursor.peek() {
        None => None,
        Some(b'Z' | b'z') => {
            let _ = cursor.next_byte();
            Some(0)
        }
        Some(b'+' | b'-') => {
            let sign = if cursor.next_byte()? == b'+' { 1 } else { -1 };
            let off_hour = cursor.take_digits_u32(2)? as i32;
            if cursor.peek() == Some(b':') {
                let _ = cursor.next_byte();
            }
            let off_min = cursor.take_digits_u32(2)? as i32;
            if off_hour > 23 || off_min > 59 {
                return None;
            }
            Some(sign * (off_hour * 3_600 + off_min * 60))
        }
        Some(_) => return None,
    };

    if !cursor.is_empty() {
        return None;
    }

    Some(ParsedRfc3339 {
        parts: DateTimeParts::new(date, time),
        offset_secs,
    })
}

const MONTHS_SHORT_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTHS_LONG_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS_SHORT_EN: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEKDAYS_LONG_EN: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

const MONTHS_SHORT_ZH_JA: [&str; 12] = [
    "1月", "2月", "3月", "4月", "5月", "6月", "7月", "8月", "9月", "10月", "11月", "12月",
];
const MONTHS_LONG_ZH: [&str; 12] = [
    "一月",
    "二月",
    "三月",
    "四月",
    "五月",
    "六月",
    "七月",
    "八月",
    "九月",
    "十月",
    "十一月",
    "十二月",
];
const WEEKDAYS_SHORT_ZH_CN: [&str; 7] = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"];
const WEEKDAYS_SHORT_ZH_TW: [&str; 7] = ["週日", "週一", "週二", "週三", "週四", "週五", "週六"];
const WEEKDAYS_LONG_ZH: [&str; 7] = [
    "星期日",
    "星期一",
    "星期二",
    "星期三",
    "星期四",
    "星期五",
    "星期六",
];

const WEEKDAYS_SHORT_JA: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];
const WEEKDAYS_LONG_JA: [&str; 7] = [
    "日曜日",
    "月曜日",
    "火曜日",
    "水曜日",
    "木曜日",
    "金曜日",
    "土曜日",
];

const MONTHS_KO: [&str; 12] = [
    "1월", "2월", "3월", "4월", "5월", "6월", "7월", "8월", "9월", "10월", "11월", "12월",
];
const WEEKDAYS_SHORT_KO: [&str; 7] = ["일", "월", "화", "수", "목", "금", "토"];
const WEEKDAYS_LONG_KO: [&str; 7] = [
    "일요일",
    "월요일",
    "화요일",
    "수요일",
    "목요일",
    "금요일",
    "토요일",
];

const MONTHS_SHORT_DE: [&str; 12] = [
    "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.", "Dez.",
];
const MONTHS_LONG_DE: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];
const WEEKDAYS_SHORT_DE: [&str; 7] = ["So.", "Mo.", "Di.", "Mi.", "Do.", "Fr.", "Sa."];
const WEEKDAYS_LONG_DE: [&str; 7] = [
    "Sonntag",
    "Montag",
    "Dienstag",
    "Mittwoch",
    "Donnerstag",
    "Freitag",
    "Samstag",
];

const MONTHS_SHORT_FR: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
    "déc.",
];
const MONTHS_LONG_FR: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];
const WEEKDAYS_SHORT_FR: [&str; 7] = ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."];
const WEEKDAYS_LONG_FR: [&str; 7] = [
    "dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi",
];

#[must_use]
pub const fn month_short_name(locale: Locale, month: u8) -> &'static str {
    let idx = month_to_index(month);
    match locale {
        Locale::EnUs => MONTHS_SHORT_EN[idx],
        Locale::ZhCn | Locale::ZhTw | Locale::JaJp => MONTHS_SHORT_ZH_JA[idx],
        Locale::KoKr => MONTHS_KO[idx],
        Locale::DeDe => MONTHS_SHORT_DE[idx],
        Locale::FrFr => MONTHS_SHORT_FR[idx],
    }
}

#[must_use]
pub const fn month_long_name(locale: Locale, month: u8) -> &'static str {
    let idx = month_to_index(month);
    match locale {
        Locale::EnUs => MONTHS_LONG_EN[idx],
        Locale::ZhCn | Locale::ZhTw => MONTHS_LONG_ZH[idx],
        Locale::JaJp => MONTHS_SHORT_ZH_JA[idx],
        Locale::KoKr => MONTHS_KO[idx],
        Locale::DeDe => MONTHS_LONG_DE[idx],
        Locale::FrFr => MONTHS_LONG_FR[idx],
    }
}

#[must_use]
pub const fn weekday_short_name(locale: Locale, weekday: Weekday) -> &'static str {
    let idx = weekday.index_sun0();
    match locale {
        Locale::EnUs => WEEKDAYS_SHORT_EN[idx],
        Locale::ZhCn => WEEKDAYS_SHORT_ZH_CN[idx],
        Locale::ZhTw => WEEKDAYS_SHORT_ZH_TW[idx],
        Locale::JaJp => WEEKDAYS_SHORT_JA[idx],
        Locale::KoKr => WEEKDAYS_SHORT_KO[idx],
        Locale::DeDe => WEEKDAYS_SHORT_DE[idx],
        Locale::FrFr => WEEKDAYS_SHORT_FR[idx],
    }
}

#[must_use]
pub const fn weekday_long_name(locale: Locale, weekday: Weekday) -> &'static str {
    let idx = weekday.index_sun0();
    match locale {
        Locale::EnUs => WEEKDAYS_LONG_EN[idx],
        Locale::ZhCn | Locale::ZhTw => WEEKDAYS_LONG_ZH[idx],
        Locale::JaJp => WEEKDAYS_LONG_JA[idx],
        Locale::KoKr => WEEKDAYS_LONG_KO[idx],
        Locale::DeDe => WEEKDAYS_LONG_DE[idx],
        Locale::FrFr => WEEKDAYS_LONG_FR[idx],
    }
}

#[must_use]
pub const fn am_pm_labels(locale: Locale) -> (&'static str, &'static str) {
    match locale {
        Locale::EnUs | Locale::DeDe | Locale::FrFr => ("AM", "PM"),
        Locale::ZhCn | Locale::ZhTw => ("上午", "下午"),
        Locale::JaJp => ("午前", "午後"),
        Locale::KoKr => ("오전", "오후"),
    }
}

#[must_use]
const fn month_to_index(month: u8) -> usize {
    if month <= 1 {
        0
    } else if month >= 12 {
        11
    } else {
        (month - 1) as usize
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateTimeFormatter {
    resolved: ResolvedDateTimeFormat,
}

impl DateTimeFormatter {
    #[must_use]
    pub const fn new(resolved: ResolvedDateTimeFormat) -> Self {
        Self { resolved }
    }

    #[must_use]
    pub fn from_global() -> Self {
        Self::new(global_date_time_format())
    }

    #[must_use]
    pub const fn resolved(&self) -> &ResolvedDateTimeFormat {
        &self.resolved
    }

    #[must_use]
    pub fn format_date(&self, date: CalendarDate) -> String {
        let locale = self.resolved.effective_locale;
        match self.resolved.settings.date_format {
            DateFormatPreference::System => {
                format_date_with_snapshot(date, &self.resolved.baseline)
            }
            DateFormatPreference::Iso8601 => {
                format!(
                    "{}-{:02}-{:02}",
                    format_year_4(date.year),
                    date.month,
                    date.day
                )
            }
            DateFormatPreference::YmdSlash => {
                format!(
                    "{}/{:02}/{:02}",
                    format_year_4(date.year),
                    date.month,
                    date.day
                )
            }
            DateFormatPreference::YmdDot => {
                format!(
                    "{}.{:02}.{:02}",
                    format_year_4(date.year),
                    date.month,
                    date.day
                )
            }
            DateFormatPreference::MdySlash => {
                format!(
                    "{:02}/{:02}/{}",
                    date.month,
                    date.day,
                    format_year_4(date.year)
                )
            }
            DateFormatPreference::DmySlash => {
                format!(
                    "{:02}/{:02}/{}",
                    date.day,
                    date.month,
                    format_year_4(date.year)
                )
            }
            DateFormatPreference::DmyDot => {
                format!(
                    "{:02}.{:02}.{}",
                    date.day,
                    date.month,
                    format_year_4(date.year)
                )
            }
            DateFormatPreference::DmyDash => {
                format!(
                    "{:02}-{:02}-{}",
                    date.day,
                    date.month,
                    format_year_4(date.year)
                )
            }
            DateFormatPreference::LocalizedShort => format_localized_short_date(date, locale),
            DateFormatPreference::LocalizedMedium => format_localized_medium_date(date, locale),
            DateFormatPreference::LocalizedLong => format_localized_long_date(date, locale),
        }
    }

    #[must_use]
    pub fn format_time(&self, time: WallTime, seconds_override: SecondsOverride) -> String {
        let show_seconds = self.resolved.effective_show_seconds(seconds_override);
        let locale = self.resolved.effective_locale;

        if self.resolved.use_24_hour {
            let mut out = String::with_capacity(8);
            if self.resolved.zero_pad_hour {
                let _ = write!(out, "{:02}:{:02}", time.hour, time.minute);
            } else {
                let _ = write!(out, "{}:{:02}", time.hour, time.minute);
            }
            if show_seconds {
                let _ = write!(out, ":{:02}", time.second);
            }
            return out;
        }

        let is_pm = time.hour >= 12;
        let hour12 = match time.hour % 12 {
            0 => 12,
            h => h,
        };
        let (am, pm) = am_pm_labels(locale);
        let period = if is_pm { pm } else { am };

        let mut out = String::with_capacity(16);
        match locale {
            Locale::ZhCn | Locale::ZhTw | Locale::JaJp => {
                out.push_str(period);
                write_clock_digits(
                    &mut out,
                    hour12,
                    time.minute,
                    time.second,
                    self.resolved.zero_pad_hour,
                    show_seconds,
                );
            }
            Locale::KoKr => {
                out.push_str(period);
                out.push(' ');
                write_clock_digits(
                    &mut out,
                    hour12,
                    time.minute,
                    time.second,
                    self.resolved.zero_pad_hour,
                    show_seconds,
                );
            }
            Locale::EnUs | Locale::DeDe | Locale::FrFr => {
                write_clock_digits(
                    &mut out,
                    hour12,
                    time.minute,
                    time.second,
                    self.resolved.zero_pad_hour,
                    show_seconds,
                );
                out.push(' ');
                out.push_str(period);
            }
        }
        out
    }

    #[must_use]
    pub fn format_date_time(
        &self,
        date_time: DateTimeParts,
        seconds_override: SecondsOverride,
    ) -> String {
        let date_str = self.format_date(date_time.date);
        let time_str = self.format_time(date_time.time, seconds_override);
        format!("{date_str} {time_str}")
    }

    #[must_use]
    pub fn format_date_range(&self, start: CalendarDate, end: CalendarDate) -> String {
        let start_str = self.format_date(start);
        if start == end {
            return start_str;
        }
        let end_str = self.format_date(end);
        format!("{start_str} – {end_str}")
    }
}

#[inline]
fn write_clock_digits(
    out: &mut String,
    hour: u8,
    minute: u8,
    second: u8,
    zero_pad_hour: bool,
    show_seconds: bool,
) {
    if zero_pad_hour {
        let _ = write!(out, "{hour:02}:{minute:02}");
    } else {
        let _ = write!(out, "{hour}:{minute:02}");
    }
    if show_seconds {
        let _ = write!(out, ":{second:02}");
    }
}

#[derive(Copy, Clone)]
struct Year4(i32);

impl std::fmt::Display for Year4 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 < 0 {
            write!(f, "-{:04}", self.0.unsigned_abs())
        } else {
            write!(f, "{:04}", self.0)
        }
    }
}

#[inline]
const fn format_year_4(year: i32) -> Year4 {
    Year4(year)
}

fn format_date_with_snapshot(date: CalendarDate, snapshot: &SystemDateTimeFormat) -> String {
    let sep = if snapshot.date_separator.is_empty() {
        "-"
    } else {
        snapshot.date_separator.as_str()
    };

    let mut out = String::with_capacity(10 + sep.len() * 2);
    let write_year = |buf: &mut String| {
        if snapshot.four_digit_year {
            let _ = write!(buf, "{}", format_year_4(date.year));
        } else {
            let _ = write!(buf, "{:02}", date.year.rem_euclid(100));
        }
    };
    let write_part = |buf: &mut String, value: u8| {
        if snapshot.zero_pad_date {
            let _ = write!(buf, "{value:02}");
        } else {
            let _ = write!(buf, "{value}");
        }
    };

    match snapshot.date_order {
        DateComponentOrder::YearMonthDay => {
            write_year(&mut out);
            out.push_str(sep);
            write_part(&mut out, date.month);
            out.push_str(sep);
            write_part(&mut out, date.day);
        }
        DateComponentOrder::MonthDayYear => {
            write_part(&mut out, date.month);
            out.push_str(sep);
            write_part(&mut out, date.day);
            out.push_str(sep);
            write_year(&mut out);
        }
        DateComponentOrder::DayMonthYear => {
            write_part(&mut out, date.day);
            out.push_str(sep);
            write_part(&mut out, date.month);
            out.push_str(sep);
            write_year(&mut out);
        }
    }
    out
}

fn format_localized_short_date(date: CalendarDate, locale: Locale) -> String {
    let yy = date.year.rem_euclid(100);
    let y4 = format_year_4(date.year);
    match locale {
        Locale::EnUs => format!("{}/{}/{yy:02}", date.month, date.day),
        Locale::ZhCn | Locale::ZhTw => format!("{y4}/{}/{}", date.month, date.day),
        Locale::JaJp => format!("{y4}/{:02}/{:02}", date.month, date.day),
        Locale::KoKr => format!("{yy:02}. {}. {}.", date.month, date.day),
        Locale::DeDe => format!("{:02}.{:02}.{yy:02}", date.day, date.month),
        Locale::FrFr => format!("{:02}/{:02}/{y4}", date.day, date.month),
    }
}

fn format_localized_medium_date(date: CalendarDate, locale: Locale) -> String {
    let month_short = month_short_name(locale, date.month);
    let y4 = format_year_4(date.year);
    match locale {
        Locale::EnUs => format!("{month_short} {}, {y4}", date.day),
        Locale::ZhCn | Locale::ZhTw | Locale::JaJp => {
            format!("{y4}年{}月{}日", date.month, date.day)
        }
        Locale::KoKr => format!("{y4}년 {}월 {}일", date.month, date.day),
        Locale::DeDe => format!("{}. {month_short} {y4}", date.day),
        Locale::FrFr => format!("{} {month_short} {y4}", date.day),
    }
}

fn format_localized_long_date(date: CalendarDate, locale: Locale) -> String {
    let weekday_long = weekday_long_name(locale, date.weekday());
    let month_long = month_long_name(locale, date.month);
    let y4 = format_year_4(date.year);
    match locale {
        Locale::EnUs => format!("{weekday_long}, {month_long} {}, {y4}", date.day),
        Locale::ZhCn | Locale::ZhTw | Locale::JaJp => {
            format!("{y4}年{}月{}日 {weekday_long}", date.month, date.day)
        }
        Locale::KoKr => format!("{y4}년 {}월 {}일 {weekday_long}", date.month, date.day),
        Locale::DeDe => format!("{weekday_long}, {}. {month_long} {y4}", date.day),
        Locale::FrFr => format!("{weekday_long} {} {month_long} {y4}", date.day),
    }
}

static GLOBAL_DATE_TIME_FORMAT: OnceLock<RwLock<ResolvedDateTimeFormat>> = OnceLock::new();
static GLOBAL_DATE_TIME_FORMAT_INITIALIZED: AtomicBool = AtomicBool::new(false);

fn global_store() -> &'static RwLock<ResolvedDateTimeFormat> {
    GLOBAL_DATE_TIME_FORMAT.get_or_init(|| RwLock::new(ResolvedDateTimeFormat::default()))
}

#[must_use]
pub fn is_global_date_time_format_initialized() -> bool {
    GLOBAL_DATE_TIME_FORMAT_INITIALIZED.load(Ordering::Acquire)
}

#[must_use]
pub fn global_date_time_format() -> ResolvedDateTimeFormat {
    global_store()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

pub fn set_global_date_time_format(resolved: ResolvedDateTimeFormat) {
    let mut guard = global_store()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = resolved;
    GLOBAL_DATE_TIME_FORMAT_INITIALIZED.store(true, Ordering::Release);
}

#[must_use]
pub fn global_date_time_format_fingerprint() -> u64 {
    global_store()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .fingerprint()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_date() -> CalendarDate {
        CalendarDate::new(2026, 12, 16).expect("valid sample date")
    }

    fn sample_time_pm() -> WallTime {
        WallTime::new(14, 30, 5).expect("valid pm time")
    }

    fn sample_time_midnight() -> WallTime {
        WallTime::new(0, 5, 9).expect("valid midnight time")
    }

    fn sample_time_noon() -> WallTime {
        WallTime::new(12, 0, 0).expect("valid noon time")
    }

    #[test]
    fn settings_serde_default_backward_compatibility() {
        let empty: DateTimeFormatSettings =
            serde_json::from_str("{}").expect("empty object should deserialize to defaults");
        assert_eq!(empty, DateTimeFormatSettings::default());
        assert_eq!(empty.region_policy, DateTimeRegionPolicy::FollowSystem);
        assert_eq!(empty.date_format, DateFormatPreference::System);
        assert_eq!(empty.clock_format, TimeClockPreference::System);
        assert_eq!(empty.seconds_display, TimeSecondsPreference::System);

        let partial: DateTimeFormatSettings =
            serde_json::from_str(r#"{"date_format":"Iso8601","clock_format":"Hour24"}"#)
                .expect("partial object should fill missing fields with defaults");
        assert_eq!(partial.region_policy, DateTimeRegionPolicy::FollowSystem);
        assert_eq!(partial.date_format, DateFormatPreference::Iso8601);
        assert_eq!(partial.clock_format, TimeClockPreference::Hour24);
        assert_eq!(partial.seconds_display, TimeSecondsPreference::System);

        let roundtrip_json =
            serde_json::to_string(&partial).expect("settings should serialize to json");
        let roundtrip: DateTimeFormatSettings =
            serde_json::from_str(&roundtrip_json).expect("roundtrip deserialize should succeed");
        assert_eq!(roundtrip, partial);
    }

    #[test]
    fn enum_index_roundtrips() {
        for (idx, item) in DateTimeRegionPolicy::ALL.into_iter().enumerate() {
            assert_eq!(item.index(), idx);
            assert_eq!(DateTimeRegionPolicy::from_index(idx), item);
        }
        assert_eq!(
            DateTimeRegionPolicy::from_index(99),
            DateTimeRegionPolicy::FollowSystem
        );

        for (idx, item) in DateFormatPreference::ALL.into_iter().enumerate() {
            assert_eq!(item.index(), idx);
            assert_eq!(DateFormatPreference::from_index(idx), item);
        }
        assert_eq!(
            DateFormatPreference::from_index(99),
            DateFormatPreference::System
        );

        for (idx, item) in TimeClockPreference::ALL.into_iter().enumerate() {
            assert_eq!(item.index(), idx);
            assert_eq!(TimeClockPreference::from_index(idx), item);
        }
        assert_eq!(
            TimeClockPreference::from_index(99),
            TimeClockPreference::System
        );

        for (idx, item) in TimeSecondsPreference::ALL.into_iter().enumerate() {
            assert_eq!(item.index(), idx);
            assert_eq!(TimeSecondsPreference::from_index(idx), item);
        }
        assert_eq!(
            TimeSecondsPreference::from_index(99),
            TimeSecondsPreference::System
        );
    }

    #[test]
    fn orthogonal_override_precedence() {
        let sys_en = SystemDateTimeFormat::from_locale(Locale::EnUs);
        let settings = DateTimeFormatSettings {
            region_policy: DateTimeRegionPolicy::FollowSystem,
            date_format: DateFormatPreference::Iso8601,
            clock_format: TimeClockPreference::Hour24,
            seconds_display: TimeSecondsPreference::Show,
        };
        let resolved = ResolvedDateTimeFormat::resolve(settings, Locale::ZhCn, sys_en.clone());
        assert_eq!(resolved.effective_locale(), Locale::EnUs);
        assert!(resolved.use_24_hour());
        assert!(resolved.show_seconds());
        let fmt = resolved.formatter();
        assert_eq!(fmt.format_date(sample_date()), "2026-12-16");
        assert_eq!(
            fmt.format_time(sample_time_pm(), SecondsOverride::FollowPreference),
            "14:30:05"
        );

        let follow_app = DateTimeFormatSettings {
            region_policy: DateTimeRegionPolicy::FollowAppLanguage,
            date_format: DateFormatPreference::System,
            clock_format: TimeClockPreference::System,
            seconds_display: TimeSecondsPreference::System,
        };
        let resolved_zh = ResolvedDateTimeFormat::resolve(follow_app, Locale::ZhCn, sys_en);
        assert_eq!(resolved_zh.effective_locale(), Locale::ZhCn);
        assert!(resolved_zh.use_24_hour());
        assert!(!resolved_zh.show_seconds());
        assert_eq!(resolved_zh.date_order(), DateComponentOrder::YearMonthDay);
        let fmt_zh = resolved_zh.formatter();
        assert_eq!(fmt_zh.format_date(sample_date()), "2026/12/16");
        assert_eq!(
            fmt_zh.format_time(sample_time_pm(), SecondsOverride::FollowPreference),
            "14:30"
        );
    }

    #[test]
    fn all_seven_locales_and_eleven_date_presets_matrix() {
        let date = sample_date();
        for locale in Locale::ALL {
            for month in 1..=12 {
                assert!(!month_short_name(locale, month).is_empty());
                assert!(!month_long_name(locale, month).is_empty());
            }
            for weekday in Weekday::ALL {
                assert!(!weekday_short_name(locale, weekday).is_empty());
                assert!(!weekday_long_name(locale, weekday).is_empty());
            }
            let (am, pm) = am_pm_labels(locale);
            assert!(!am.is_empty());
            assert!(!pm.is_empty());

            for preset in DateFormatPreference::ALL {
                let settings = DateTimeFormatSettings {
                    region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                    date_format: preset,
                    clock_format: TimeClockPreference::System,
                    seconds_display: TimeSecondsPreference::System,
                };
                let resolved = ResolvedDateTimeFormat::resolve(
                    settings,
                    locale,
                    SystemDateTimeFormat::from_locale(locale),
                );
                let formatted = resolved.formatter().format_date(date);
                assert!(!formatted.is_empty());
            }
        }
    }

    #[test]
    fn localized_date_presets_exact_examples_per_locale() {
        let date = sample_date();

        let format_preset = |locale: Locale, preset: DateFormatPreference| {
            let settings = DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                date_format: preset,
                ..DateTimeFormatSettings::default()
            };
            ResolvedDateTimeFormat::resolve(
                settings,
                locale,
                SystemDateTimeFormat::from_locale(locale),
            )
            .formatter()
            .format_date(date)
        };

        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::Iso8601),
            "2026-12-16"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::YmdSlash),
            "2026/12/16"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::YmdDot),
            "2026.12.16"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::MdySlash),
            "12/16/2026"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::DmySlash),
            "16/12/2026"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::DmyDot),
            "16.12.2026"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::DmyDash),
            "16-12-2026"
        );

        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::LocalizedShort),
            "12/16/26"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::LocalizedMedium),
            "Dec 16, 2026"
        );
        assert_eq!(
            format_preset(Locale::EnUs, DateFormatPreference::LocalizedLong),
            "Wednesday, December 16, 2026"
        );

        assert_eq!(
            format_preset(Locale::ZhCn, DateFormatPreference::LocalizedMedium),
            "2026年12月16日"
        );
        assert_eq!(
            format_preset(Locale::ZhCn, DateFormatPreference::LocalizedLong),
            "2026年12月16日 星期三"
        );
        assert_eq!(
            format_preset(Locale::ZhTw, DateFormatPreference::LocalizedLong),
            "2026年12月16日 星期三"
        );
        assert_eq!(
            format_preset(Locale::JaJp, DateFormatPreference::LocalizedLong),
            "2026年12月16日 水曜日"
        );
        assert_eq!(
            format_preset(Locale::KoKr, DateFormatPreference::LocalizedShort),
            "26. 12. 16."
        );
        assert_eq!(
            format_preset(Locale::KoKr, DateFormatPreference::LocalizedMedium),
            "2026년 12월 16일"
        );
        assert_eq!(
            format_preset(Locale::KoKr, DateFormatPreference::LocalizedLong),
            "2026년 12월 16일 수요일"
        );
        assert_eq!(
            format_preset(Locale::DeDe, DateFormatPreference::LocalizedShort),
            "16.12.26"
        );
        assert_eq!(
            format_preset(Locale::DeDe, DateFormatPreference::LocalizedMedium),
            "16. Dez. 2026"
        );
        assert_eq!(
            format_preset(Locale::DeDe, DateFormatPreference::LocalizedLong),
            "Mittwoch, 16. Dezember 2026"
        );
        assert_eq!(
            format_preset(Locale::FrFr, DateFormatPreference::LocalizedShort),
            "16/12/2026"
        );
        assert_eq!(
            format_preset(Locale::FrFr, DateFormatPreference::LocalizedMedium),
            "16 déc. 2026"
        );
        assert_eq!(
            format_preset(Locale::FrFr, DateFormatPreference::LocalizedLong),
            "mercredi 16 décembre 2026"
        );
    }

    #[test]
    fn clock_format_and_seconds_override_matrix() {
        let make_fmt = |locale: Locale, clock: TimeClockPreference, secs: TimeSecondsPreference| {
            let settings = DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                date_format: DateFormatPreference::Iso8601,
                clock_format: clock,
                seconds_display: secs,
            };
            ResolvedDateTimeFormat::resolve(
                settings,
                locale,
                SystemDateTimeFormat::from_locale(locale),
            )
            .formatter()
        };

        let en_12 = make_fmt(
            Locale::EnUs,
            TimeClockPreference::Hour12,
            TimeSecondsPreference::Hide,
        );
        assert_eq!(
            en_12.format_time(sample_time_pm(), SecondsOverride::FollowPreference),
            "2:30 PM"
        );
        assert_eq!(
            en_12.format_time(sample_time_pm(), SecondsOverride::ForceShow),
            "2:30:05 PM"
        );
        assert_eq!(
            en_12.format_time(sample_time_midnight(), SecondsOverride::FollowPreference),
            "12:05 AM"
        );
        assert_eq!(
            en_12.format_time(sample_time_noon(), SecondsOverride::FollowPreference),
            "12:00 PM"
        );

        let zh_12 = make_fmt(
            Locale::ZhCn,
            TimeClockPreference::Hour12,
            TimeSecondsPreference::Show,
        );
        assert_eq!(
            zh_12.format_time(sample_time_pm(), SecondsOverride::FollowPreference),
            "下午2:30:05"
        );
        assert_eq!(
            zh_12.format_time(sample_time_pm(), SecondsOverride::ForceHide),
            "下午2:30"
        );

        let ja_12 = make_fmt(
            Locale::JaJp,
            TimeClockPreference::Hour12,
            TimeSecondsPreference::Hide,
        );
        assert_eq!(
            ja_12.format_time(sample_time_midnight(), SecondsOverride::FollowPreference),
            "午前12:05"
        );

        let ko_12 = make_fmt(
            Locale::KoKr,
            TimeClockPreference::Hour12,
            TimeSecondsPreference::Hide,
        );
        assert_eq!(
            ko_12.format_time(sample_time_pm(), SecondsOverride::FollowPreference),
            "오후 2:30"
        );

        let de_24 = make_fmt(
            Locale::DeDe,
            TimeClockPreference::Hour24,
            TimeSecondsPreference::Show,
        );
        assert_eq!(
            de_24.format_date_time(
                DateTimeParts::new(sample_date(), sample_time_midnight()),
                SecondsOverride::FollowPreference,
            ),
            "2026-12-16 00:05:09"
        );
        assert_eq!(
            de_24.format_date_range(sample_date(), sample_date()),
            "2026-12-16"
        );
        assert_eq!(
            de_24.format_date_range(
                CalendarDate::new(2026, 12, 16).expect("valid start"),
                CalendarDate::new(2026, 12, 20).expect("valid end"),
            ),
            "2026-12-16 – 2026-12-20"
        );
    }

    #[test]
    fn gregorian_weekday_and_leap_century_years() {
        assert!(CalendarDate::is_leap_year(2000));
        assert!(CalendarDate::is_leap_year(2024));
        assert!(!CalendarDate::is_leap_year(1900));
        assert!(!CalendarDate::is_leap_year(2100));
        assert!(CalendarDate::is_leap_year(2400));

        assert!(CalendarDate::new(2000, 2, 29).is_some());
        assert!(CalendarDate::new(1900, 2, 29).is_none());
        assert!(CalendarDate::new(2025, 2, 29).is_none());
        assert!(CalendarDate::new(2026, 4, 31).is_none());
        assert!(CalendarDate::new(2026, 0, 10).is_none());
        assert!(CalendarDate::new(2026, 13, 10).is_none());

        assert_eq!(
            CalendarDate::new(1970, 1, 1).expect("epoch").weekday(),
            Weekday::Thursday
        );
        assert_eq!(
            CalendarDate::new(2000, 2, 29).expect("leap 2000").weekday(),
            Weekday::Tuesday
        );
        assert_eq!(
            CalendarDate::new(1900, 3, 1)
                .expect("century 1900")
                .weekday(),
            Weekday::Thursday
        );
        assert_eq!(sample_date().weekday(), Weekday::Wednesday);
    }

    #[test]
    fn rfc3339_and_iso8601_zero_slice_parser() {
        assert_eq!(parse_iso8601_date("2026-12-16"), Some(sample_date()));
        assert_eq!(parse_iso8601_date("  2026-12-16  "), Some(sample_date()));
        assert!(parse_iso8601_date("2025-02-29").is_none());
        assert!(parse_iso8601_date("2026-12-16T00:00:00Z").is_none());
        assert!(parse_iso8601_date("中文非ASCII输入").is_none());

        let utc = parse_rfc3339("1970-01-01T00:00:00Z").expect("epoch rfc3339");
        assert_eq!(utc.offset_secs, Some(0));
        assert_eq!(utc.unix_secs(), Some(0));

        let with_offset =
            parse_rfc3339("2026-12-16T08:07:51.987654+08:00").expect("offset with fraction");
        assert_eq!(with_offset.parts.date, sample_date());
        assert_eq!(with_offset.parts.time, WallTime::new(8, 7, 51).expect("t"));
        assert_eq!(with_offset.offset_secs, Some(8 * 3_600));

        let equivalent_utc = parse_rfc3339("2026-12-16T00:07:51Z").expect("equivalent utc");
        assert_eq!(with_offset.unix_secs(), equivalent_utc.unix_secs());

        let naive = parse_rfc3339("2026-12-16 14:30").expect("naive without seconds");
        assert_eq!(naive.parts.time, WallTime::new(14, 30, 0).expect("t"));
        assert_eq!(naive.offset_secs, None);
        assert_eq!(naive.unix_secs(), None);

        for malformed in [
            "",
            "2026-12-16T",
            "2026-12-16T24:00:00Z",
            "2026-12-16T12:60:00Z",
            "2026-12-16T12:00:00.Z",
            "2026-12-16T12:00:00+25:00",
            "2026-12-16T12:00:00+08:60",
            "2026-12-16T12:00:00Zextra",
            "日本語テスト",
        ] {
            assert!(
                parse_rfc3339(malformed).is_none(),
                "expected None for malformed input: {malformed}"
            );
        }
    }

    #[test]
    fn resolved_fingerprint_determinism_and_sensitivity() {
        let sys_a = SystemDateTimeFormat::from_locale(Locale::EnUs);
        let base = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings::default(),
            Locale::EnUs,
            sys_a.clone(),
        );
        let same = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings::default(),
            Locale::EnUs,
            sys_a.clone(),
        );
        assert_eq!(base.fingerprint(), same.fingerprint());

        let diff_policy = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            sys_a.clone(),
        );
        assert_ne!(base.fingerprint(), diff_policy.fingerprint());

        let diff_date = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                date_format: DateFormatPreference::Iso8601,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            sys_a.clone(),
        );
        assert_ne!(base.fingerprint(), diff_date.fingerprint());

        let diff_clock = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                clock_format: TimeClockPreference::Hour24,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            sys_a.clone(),
        );
        assert_ne!(base.fingerprint(), diff_clock.fingerprint());

        let diff_seconds = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                seconds_display: TimeSecondsPreference::Show,
                ..DateTimeFormatSettings::default()
            },
            Locale::EnUs,
            sys_a.clone(),
        );
        assert_ne!(base.fingerprint(), diff_seconds.fingerprint());

        let mut sys_b = sys_a;
        sys_b.use_24_hour = true;
        let diff_sys =
            ResolvedDateTimeFormat::resolve(DateTimeFormatSettings::default(), Locale::EnUs, sys_b);
        assert_ne!(base.fingerprint(), diff_sys.fingerprint());
    }

    #[test]
    fn global_date_time_format_roundtrip() {
        let previous = global_date_time_format();
        let target = ResolvedDateTimeFormat::resolve(
            DateTimeFormatSettings {
                region_policy: DateTimeRegionPolicy::FollowAppLanguage,
                date_format: DateFormatPreference::Iso8601,
                clock_format: TimeClockPreference::Hour24,
                seconds_display: TimeSecondsPreference::Show,
            },
            Locale::JaJp,
            SystemDateTimeFormat::from_locale(Locale::JaJp),
        );
        set_global_date_time_format(target.clone());
        assert_eq!(global_date_time_format(), target);
        assert_eq!(global_date_time_format_fingerprint(), target.fingerprint());
        assert_eq!(
            DateTimeFormatter::from_global().format_date(sample_date()),
            "2026-12-16"
        );
        set_global_date_time_format(previous);
    }
}
