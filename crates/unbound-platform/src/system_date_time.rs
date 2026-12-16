//! lang-allow: CJK 区域日期模式串解析单测断言
//! 跨平台操作系统日期时间格式只读探测与本地时区时间换算模块。
//!
//! 遵循「纯逻辑层 + 原生平台后端层」分层范式（零新增第三方依赖、零磁盘 I/O，符合 ADR-0062）：
//! * 最高优先级支持 `UNBOUND_DATETIME_FORMAT` 环境变量覆写（便于跨平台无头测试与确定性验证）；
//! * Windows：复用已开启的 `Win32_Globalization` 调用 `GetLocaleInfoEx`（用户默认区域）读取
//!   `LOCALE_SSHORTDATE`、`LOCALE_SLONGDATE`、`LOCALE_SSHORTTIME`、`LOCALE_STIMEFORMAT` 与
//!   `LOCALE_ITIME`，本地时间换算复用 `FileTimeToLocalFileTime` 与 `GetLocalTime`；
//! * Unix：按 `LC_ALL` > `LC_TIME` > `LANG` 确定区域标签，结合 `libc::nl_langinfo_l` /
//!   `libc::nl_langinfo`（`D_FMT` / `T_FMT` / `T_FMT_AMPM`）解析原生格式，本地时间换算使用
//!   `libc::localtime_r`；
//! * 遇到任意未知或畸形自定义格式串时一律安全降级至对应区域的内置默认规则，严禁 panic。

use crate::system_locale::normalize_locale_tag;

/// 平台原生短日期的年月日排列顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlatformDateOrder {
    /// 年-月-日（如 `2026-12-16`、`2026/12/16`）。
    Ymd,
    /// 月-日-年（如 `12/16/2026`）。
    Mdy,
    /// 日-月-年（如 `16/12/2026`、`16.12.2026`）。
    Dmy,
}

/// 操作系统原生日期与时间格式的结构化只读快照。
///
/// 仅承载平台探测得到的纯数据字段，不依赖 `unbound-theme`，便于上层运行时零损耗映射。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlatformDateTimeFormat {
    /// 探测来源的规范化 BCP-47 区域标签（如 `"zh-CN"`、`"en-US"`、`"de-DE"`）。
    pub locale_tag: Option<String>,
    /// 短日期的年月日排列顺序。
    pub date_order: PlatformDateOrder,
    /// 短日期分隔符（如 `"-"`、`"/"`、`"."`）。
    pub date_separator: String,
    /// 短日期中的月份是否补零（两位数，如 `MM` / `%m`）。
    pub pad_month: bool,
    /// 短日期中的日期是否补零（两位数，如 `dd` / `%d`）。
    pub pad_day: bool,
    /// 短日期年份是否使用 4 位数字（如 `yyyy` / `%Y` 为 `true`，`yy` / `%y` 为 `false`）。
    pub four_digit_year: bool,
    /// 系统默认是否采用 24 小时制（`true` 为 24 小时制，`false` 为 12 小时制）。
    pub use_24_hour: bool,
    /// 系统默认短时间格式是否包含秒数。
    pub show_seconds_by_default: bool,
    /// 短时间小时字段是否补零（如 `HH` / `hh` / `%H` / `%I` 为 `true`，`H` / `h` / `%-H` / `%k` / `%l` 为 `false`）。
    pub zero_pad_hour: bool,
    /// 操作系统返回的原始短日期模式串（如 Win32 `LOCALE_SSHORTDATE` 或 POSIX `D_FMT`）。
    pub short_date_pattern: Option<String>,
    /// 操作系统返回的原始长日期模式串（如 Win32 `LOCALE_SLONGDATE`）。
    pub long_date_pattern: Option<String>,
    /// 操作系统返回的原始短时间模式串（如 Win32 `LOCALE_SSHORTTIME`）。
    pub short_time_pattern: Option<String>,
    /// 操作系统返回的原始完整时间模式串（如 Win32 `LOCALE_STIMEFORMAT` 或 POSIX `T_FMT`）。
    pub time_pattern: Option<String>,
}

impl Default for PlatformDateTimeFormat {
    fn default() -> Self {
        Self {
            locale_tag: None,
            date_order: PlatformDateOrder::Ymd,
            date_separator: "-".to_owned(),
            pad_month: true,
            pad_day: true,
            four_digit_year: true,
            use_24_hour: true,
            show_seconds_by_default: false,
            zero_pad_hour: true,
            short_date_pattern: None,
            long_date_pattern: None,
            short_time_pattern: None,
            time_pattern: None,
        }
    }
}

impl PlatformDateTimeFormat {
    /// 按给定 BCP-47 区域标签构造内置安全降级默认值。
    ///
    /// 当系统未返回格式串，或返回了未知/畸形的自定义模式串时，以本方法生成稳定回退基线。
    #[must_use]
    pub fn fallback_for_locale(locale_tag: Option<&str>) -> Self {
        let normalized = locale_tag.and_then(normalize_locale_tag);
        let Some(tag) = normalized.as_deref() else {
            return Self::default();
        };
        let lower = tag.to_ascii_lowercase();
        let mut parts = lower.split('-');
        let lang = parts.next().unwrap_or("");
        let second = parts.next().unwrap_or("");
        let third = parts.next().unwrap_or("");

        let region = if third.len() == 2 {
            third
        } else if second.len() == 2 {
            second
        } else {
            ""
        };

        let (date_order, date_separator, pad_month, pad_day, use_24_hour) = match (lang, region) {
            ("en", "us") | ("en", "") => (PlatformDateOrder::Mdy, "/", false, false, false),
            ("en", "ca") => (PlatformDateOrder::Ymd, "-", true, true, true),
            ("en", _) | ("fr", _) | ("es", _) | ("it", _) | ("pt", _) => {
                (PlatformDateOrder::Dmy, "/", true, true, true)
            }
            ("de", _) | ("ru", _) | ("nb", _) | ("no", _) | ("fi", _) | ("pl", _) | ("cs", _) => {
                (PlatformDateOrder::Dmy, ".", true, true, true)
            }
            ("zh", "tw") | ("zh", "hk") | ("zh", "mo") => {
                (PlatformDateOrder::Ymd, "/", false, false, false)
            }
            ("zh", _) => (PlatformDateOrder::Ymd, "/", false, false, true),
            ("ja", _) => (PlatformDateOrder::Ymd, "/", true, true, true),
            ("ko", _) => (PlatformDateOrder::Ymd, "-", true, true, false),
            _ => (PlatformDateOrder::Ymd, "-", true, true, true),
        };

        Self {
            locale_tag: normalized,
            date_order,
            date_separator: date_separator.to_owned(),
            pad_month,
            pad_day,
            four_digit_year: true,
            use_24_hour,
            show_seconds_by_default: false,
            zero_pad_hour: use_24_hour,
            short_date_pattern: None,
            long_date_pattern: None,
            short_time_pattern: None,
            time_pattern: None,
        }
    }
}

/// 平台本地时区换算得到的公历日期与挂钟时间纯值快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlatformDateTimeParts {
    /// 公历年份（如 `2026`）。
    pub year: i32,
    /// 公历月份（`1..=12`）。
    pub month: u8,
    /// 公历日期（`1..=31`）。
    pub day: u8,
    /// 小时（`0..=23`）。
    pub hour: u8,
    /// 分钟（`0..=59`）。
    pub minute: u8,
    /// 秒数（`0..=59`）。
    pub second: u8,
}

/// 日期字段类型标记（内部用于按出现顺序推导 `PlatformDateOrder`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DateFieldKind {
    Year,
    Month,
    Day,
}

/// 单个日期模式解析结果。
#[derive(Clone, Debug, PartialEq, Eq)]
struct ParsedDatePattern {
    order: PlatformDateOrder,
    separator: Option<String>,
    pad_month: bool,
    pad_day: bool,
    four_digit_year: bool,
}

/// 时间模式解析结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ParsedTimePattern {
    use_24_hour: Option<bool>,
    has_seconds: bool,
    zero_pad_hour: Option<bool>,
}

/// 将 3 个有序日期字段映射为 [`PlatformDateOrder`]。
fn classify_date_order(fields: [DateFieldKind; 3]) -> Option<PlatformDateOrder> {
    match fields {
        [
            DateFieldKind::Year,
            DateFieldKind::Month,
            DateFieldKind::Day,
        ] => Some(PlatformDateOrder::Ymd),
        [
            DateFieldKind::Month,
            DateFieldKind::Day,
            DateFieldKind::Year,
        ] => Some(PlatformDateOrder::Mdy),
        [
            DateFieldKind::Day,
            DateFieldKind::Month,
            DateFieldKind::Year,
        ] => Some(PlatformDateOrder::Dmy),
        _ => None,
    }
}

/// 规范化从模式串两个日期字段之间提取出的原始分隔符。
///
/// 仅接纳对称数字日期分隔标点与空格（`'-'`、`'.'`、`'/'`、`' '`），避免将 CJK 单位字
/// （如 `"年"`、`"년"`）误提取为重复拼接分隔符。
fn sanitize_date_separator(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        if cleaned.contains(' ') {
            return Some(" ".to_owned());
        }
        return None;
    }
    if trimmed.chars().count() > 4
        || !trimmed
            .chars()
            .all(|ch| matches!(ch, '-' | '/' | '.' | ' '))
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// 校验两段日期字段之间的分隔符是否对称一致，不一致或非标点时返回 `None` 以安全回退区域默认值。
fn resolve_symmetric_date_separator(first: &str, second: &str) -> Option<String> {
    let sep1 = sanitize_date_separator(first)?;
    let sep2 = sanitize_date_separator(second)?;
    if sep1 == sep2 { Some(sep1) } else { None }
}

/// 解析 Win32 NLS 短日期模式串（如 `yyyy-MM-dd`、`M/d/yyyy`、`dd.MM.yyyy`）。
///
/// 跳过单引号 `'...'` 包裹的字面量，避免字面量中的 `y`/`M`/`d` 干扰字段顺序判定。
fn parse_win32_short_date_pattern(pattern: &str) -> Option<ParsedDatePattern> {
    let mut fields: Vec<DateFieldKind> = Vec::with_capacity(3);
    let mut pad_month = true;
    let mut pad_day = true;
    let mut four_digit_year = true;
    let mut sep_between_first_two = String::new();
    let mut sep_between_second_third = String::new();
    let mut in_quotes = false;

    let chars: Vec<char> = pattern.chars().collect();
    let mut idx = 0usize;
    while idx < chars.len() {
        let ch = chars[idx];
        if ch == '\'' {
            if in_quotes && chars.get(idx + 1) == Some(&'\'') {
                // 连续两个单引号表示转义单引号字面量。
                if fields.len() == 1 {
                    sep_between_first_two.push('\'');
                } else if fields.len() == 2 {
                    sep_between_second_third.push('\'');
                }
                idx += 2;
                continue;
            }
            in_quotes = !in_quotes;
            idx += 1;
            continue;
        }
        if in_quotes {
            if fields.len() == 1 {
                sep_between_first_two.push(ch);
            } else if fields.len() == 2 {
                sep_between_second_third.push(ch);
            }
            idx += 1;
            continue;
        }

        let token = match ch {
            'y' => Some(DateFieldKind::Year),
            'M' => Some(DateFieldKind::Month),
            'd' => Some(DateFieldKind::Day),
            _ => None,
        };
        if let Some(kind) = token {
            let start = idx;
            while idx < chars.len() && chars[idx] == ch {
                idx += 1;
            }
            let run_len = idx - start;
            // Win32 中 `ddd`/`dddd` 表示星期名而非日期数字，跳过以免干扰 `d`/`dd`。
            if kind == DateFieldKind::Day && run_len >= 3 {
                continue;
            }
            if !fields.contains(&kind) {
                match kind {
                    DateFieldKind::Year => four_digit_year = run_len >= 4,
                    DateFieldKind::Month => pad_month = run_len >= 2,
                    DateFieldKind::Day => pad_day = run_len >= 2,
                }
                fields.push(kind);
            }
        } else {
            if fields.len() == 1 {
                sep_between_first_two.push(ch);
            } else if fields.len() == 2 {
                sep_between_second_third.push(ch);
            }
            idx += 1;
        }
    }

    if fields.len() != 3 {
        return None;
    }
    let order = classify_date_order([fields[0], fields[1], fields[2]])?;
    let separator =
        resolve_symmetric_date_separator(&sep_between_first_two, &sep_between_second_third);
    Some(ParsedDatePattern {
        order,
        separator,
        pad_month,
        pad_day,
        four_digit_year,
    })
}

/// 解析 Win32 NLS 时间模式串（如 `HH:mm`、`h:mm tt`、`HH:mm:ss`）。
///
/// 跳过单引号 `'...'` 包裹的字面量，提取 12/24 小时制标记与是否包含秒字段。
fn parse_win32_time_pattern(pattern: &str) -> ParsedTimePattern {
    let mut use_24_hour = None;
    let mut has_seconds = false;
    let mut zero_pad_hour = None;
    let mut in_quotes = false;

    let chars: Vec<char> = pattern.chars().collect();
    let mut idx = 0usize;
    while idx < chars.len() {
        let ch = chars[idx];
        if ch == '\'' {
            if in_quotes && chars.get(idx + 1) == Some(&'\'') {
                idx += 2;
                continue;
            }
            in_quotes = !in_quotes;
            idx += 1;
            continue;
        }
        if !in_quotes {
            match ch {
                'H' | 'h' => {
                    let start = idx;
                    while idx < chars.len() && chars[idx] == ch {
                        idx += 1;
                    }
                    if use_24_hour.is_none() {
                        use_24_hour = Some(ch == 'H');
                    }
                    if zero_pad_hour.is_none() {
                        zero_pad_hour = Some(idx - start >= 2);
                    }
                    continue;
                }
                's' => has_seconds = true,
                _ => {}
            }
        }
        idx += 1;
    }

    ParsedTimePattern {
        use_24_hour,
        has_seconds,
        zero_pad_hour,
    }
}

/// 解析 Win32 NLS 原始区域格式信息为结构化 [`PlatformDateTimeFormat`]。
///
/// 任何缺失、未知或畸形模式串都会安全回退至对应区域的内置默认规则，绝不 panic。
#[must_use]
pub fn parse_win32_date_time_format(
    locale_tag: Option<&str>,
    short_date: Option<&str>,
    long_date: Option<&str>,
    short_time: Option<&str>,
    time_format: Option<&str>,
    itime: Option<&str>,
) -> PlatformDateTimeFormat {
    let mut result = PlatformDateTimeFormat::fallback_for_locale(locale_tag);

    let short_date_trimmed = short_date.map(str::trim).filter(|s| !s.is_empty());
    let long_date_trimmed = long_date.map(str::trim).filter(|s| !s.is_empty());
    let short_time_trimmed = short_time.map(str::trim).filter(|s| !s.is_empty());
    let time_format_trimmed = time_format.map(str::trim).filter(|s| !s.is_empty());

    if let Some(pat) = short_date_trimmed
        && let Some(parsed) = parse_win32_short_date_pattern(pat)
    {
        result.date_order = parsed.order;
        result.pad_month = parsed.pad_month;
        result.pad_day = parsed.pad_day;
        result.four_digit_year = parsed.four_digit_year;
        if let Some(sep) = parsed.separator {
            result.date_separator = sep;
        }
    }

    let parsed_short_time = short_time_trimmed.map(parse_win32_time_pattern);
    let parsed_full_time = time_format_trimmed.map(parse_win32_time_pattern);

    if let Some(use_24) = parsed_short_time
        .and_then(|p| p.use_24_hour)
        .or_else(|| parsed_full_time.and_then(|p| p.use_24_hour))
    {
        result.use_24_hour = use_24;
    } else if let Some(flag) = itime.map(str::trim) {
        if flag == "1" {
            result.use_24_hour = true;
        } else if flag == "0" {
            result.use_24_hour = false;
        }
    }

    if let Some(zero_pad) = parsed_short_time
        .and_then(|p| p.zero_pad_hour)
        .or_else(|| parsed_full_time.and_then(|p| p.zero_pad_hour))
    {
        result.zero_pad_hour = zero_pad;
    } else {
        result.zero_pad_hour = result.use_24_hour;
    }

    if let Some(parsed) = parsed_short_time {
        result.show_seconds_by_default = parsed.has_seconds;
    } else if let Some(parsed) = parsed_full_time {
        result.show_seconds_by_default = parsed.has_seconds;
    }

    result.short_date_pattern = short_date_trimmed.map(str::to_owned);
    result.long_date_pattern = long_date_trimmed.map(str::to_owned);
    result.short_time_pattern = short_time_trimmed.map(str::to_owned);
    result.time_pattern = time_format_trimmed.map(str::to_owned);
    result
}

/// 解析 POSIX `strftime` 短日期格式串（`D_FMT`，如 `%Y-%m-%d`、`%m/%d/%Y`、`%d.%m.%Y`、`%F`、`%D`）。
fn parse_posix_date_pattern(pattern: &str) -> Option<ParsedDatePattern> {
    let mut fields: Vec<DateFieldKind> = Vec::with_capacity(3);
    let mut pad_month = true;
    let mut pad_day = true;
    let mut four_digit_year = true;
    let mut sep_between_first_two = String::new();
    let mut sep_between_second_third = String::new();

    let chars: Vec<char> = pattern.chars().collect();
    let mut idx = 0usize;
    while idx < chars.len() {
        let ch = chars[idx];
        if ch != '%' {
            if fields.len() == 1 {
                sep_between_first_two.push(ch);
            } else if fields.len() == 2 {
                sep_between_second_third.push(ch);
            }
            idx += 1;
            continue;
        }

        idx += 1;
        if idx >= chars.len() {
            break;
        }
        if chars[idx] == '%' {
            if fields.len() == 1 {
                sep_between_first_two.push('%');
            } else if fields.len() == 2 {
                sep_between_second_third.push('%');
            }
            idx += 1;
            continue;
        }

        // 跳过可选 POSIX/glibc 标志与宽度修饰符（如 `-`、`_`、`0`、`^`、`#`、数字、`E`、`O`）。
        let mut no_pad = false;
        while idx < chars.len() {
            match chars[idx] {
                '-' | '_' => {
                    no_pad = true;
                    idx += 1;
                }
                '0' | '^' | '#' | '+' | 'E' | 'O' => {
                    idx += 1;
                }
                c if c.is_ascii_digit() => {
                    idx += 1;
                }
                _ => break,
            }
        }
        if idx >= chars.len() {
            break;
        }

        let spec = chars[idx];
        idx += 1;
        match spec {
            'F' => {
                return Some(ParsedDatePattern {
                    order: PlatformDateOrder::Ymd,
                    separator: Some("-".to_owned()),
                    pad_month: true,
                    pad_day: true,
                    four_digit_year: true,
                });
            }
            'D' => {
                return Some(ParsedDatePattern {
                    order: PlatformDateOrder::Mdy,
                    separator: Some("/".to_owned()),
                    pad_month: true,
                    pad_day: true,
                    four_digit_year: false,
                });
            }
            'Y' | 'G' => {
                if !fields.contains(&DateFieldKind::Year) {
                    four_digit_year = true;
                    fields.push(DateFieldKind::Year);
                }
            }
            'y' | 'g' => {
                if !fields.contains(&DateFieldKind::Year) {
                    four_digit_year = false;
                    fields.push(DateFieldKind::Year);
                }
            }
            'm' | 'b' | 'B' | 'h' => {
                if !fields.contains(&DateFieldKind::Month) {
                    pad_month = !no_pad;
                    fields.push(DateFieldKind::Month);
                }
            }
            'd' => {
                if !fields.contains(&DateFieldKind::Day) {
                    pad_day = !no_pad;
                    fields.push(DateFieldKind::Day);
                }
            }
            'e' if !fields.contains(&DateFieldKind::Day) => {
                pad_day = false;
                fields.push(DateFieldKind::Day);
            }
            _ => {}
        }
    }

    if fields.len() != 3 {
        return None;
    }
    let order = classify_date_order([fields[0], fields[1], fields[2]])?;
    let separator =
        resolve_symmetric_date_separator(&sep_between_first_two, &sep_between_second_third);
    Some(ParsedDatePattern {
        order,
        separator,
        pad_month,
        pad_day,
        four_digit_year,
    })
}

/// 解析 POSIX `strftime` 时间格式串（`T_FMT` / `T_FMT_AMPM`）。
fn parse_posix_time_pattern(pattern: &str) -> ParsedTimePattern {
    let mut use_24_hour = None;
    let mut has_seconds = false;
    let mut zero_pad_hour = None;

    let chars: Vec<char> = pattern.chars().collect();
    let mut idx = 0usize;
    while idx < chars.len() {
        if chars[idx] != '%' {
            idx += 1;
            continue;
        }
        idx += 1;
        if idx >= chars.len() {
            break;
        }
        if chars[idx] == '%' {
            idx += 1;
            continue;
        }
        let mut no_pad = false;
        while idx < chars.len()
            && (matches!(chars[idx], '-' | '_' | '0' | '^' | '#' | '+' | 'E' | 'O')
                || chars[idx].is_ascii_digit())
        {
            if matches!(chars[idx], '-' | '_') {
                no_pad = true;
            }
            idx += 1;
        }
        if idx >= chars.len() {
            break;
        }
        let spec = chars[idx];
        idx += 1;
        match spec {
            'H' | 'R' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(true);
                }
                if zero_pad_hour.is_none() {
                    zero_pad_hour = Some(!no_pad);
                }
            }
            'k' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(true);
                }
                if zero_pad_hour.is_none() {
                    zero_pad_hour = Some(false);
                }
            }
            'T' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(true);
                }
                if zero_pad_hour.is_none() {
                    zero_pad_hour = Some(!no_pad);
                }
                has_seconds = true;
            }
            'I' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(false);
                }
                if zero_pad_hour.is_none() {
                    zero_pad_hour = Some(!no_pad);
                }
            }
            'l' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(false);
                }
                if zero_pad_hour.is_none() {
                    zero_pad_hour = Some(false);
                }
            }
            'p' | 'P' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(false);
                }
            }
            'r' => {
                if use_24_hour.is_none() {
                    use_24_hour = Some(false);
                }
                if zero_pad_hour.is_none() {
                    zero_pad_hour = Some(!no_pad);
                }
                has_seconds = true;
            }
            'S' => {
                has_seconds = true;
            }
            _ => {}
        }
    }

    ParsedTimePattern {
        use_24_hour,
        has_seconds,
        zero_pad_hour,
    }
}

/// 解析 POSIX `nl_langinfo` 返回的原始格式串为结构化 [`PlatformDateTimeFormat`]。
///
/// 任何缺失、未知或畸形格式串都会安全降级至对应区域的内置默认规则，严禁 panic。
#[must_use]
pub fn parse_posix_date_time_format(
    locale_tag: Option<&str>,
    d_fmt: Option<&str>,
    t_fmt: Option<&str>,
    t_fmt_ampm: Option<&str>,
) -> PlatformDateTimeFormat {
    let mut result = PlatformDateTimeFormat::fallback_for_locale(locale_tag);

    let d_fmt_trimmed = d_fmt.map(str::trim).filter(|s| !s.is_empty());
    let t_fmt_trimmed = t_fmt.map(str::trim).filter(|s| !s.is_empty());
    let t_fmt_ampm_trimmed = t_fmt_ampm.map(str::trim).filter(|s| !s.is_empty());

    if let Some(pat) = d_fmt_trimmed
        && let Some(parsed) = parse_posix_date_pattern(pat)
    {
        result.date_order = parsed.order;
        result.pad_month = parsed.pad_month;
        result.pad_day = parsed.pad_day;
        result.four_digit_year = parsed.four_digit_year;
        if let Some(sep) = parsed.separator {
            result.date_separator = sep;
        }
    }

    let parsed_t = t_fmt_trimmed.map(parse_posix_time_pattern);
    let parsed_ampm = t_fmt_ampm_trimmed.map(parse_posix_time_pattern);

    if let Some(use_24) = parsed_t
        .and_then(|p| p.use_24_hour)
        .or_else(|| parsed_ampm.and_then(|p| p.use_24_hour))
    {
        result.use_24_hour = use_24;
    }

    if let Some(zero_pad) = parsed_t
        .and_then(|p| p.zero_pad_hour)
        .or_else(|| parsed_ampm.and_then(|p| p.zero_pad_hour))
    {
        result.zero_pad_hour = zero_pad;
    } else {
        result.zero_pad_hour = result.use_24_hour;
    }

    if let Some(parsed) = parsed_t {
        result.show_seconds_by_default = parsed.has_seconds;
        if !parsed.has_seconds {
            result.short_time_pattern = t_fmt_trimmed.map(str::to_owned);
        }
    }

    result.short_date_pattern = d_fmt_trimmed.map(str::to_owned);
    result.time_pattern = t_fmt_trimmed.map(str::to_owned);
    result
}

/// 按 POSIX `LC_ALL` > `LC_TIME` > `LANG` 优先级解析时间区域标签。
#[must_use]
pub fn parse_posix_time_locale_env(
    lc_all: Option<&str>,
    lc_time: Option<&str>,
    lang: Option<&str>,
) -> Option<String> {
    for candidate in [lc_all, lc_time, lang].into_iter().flatten() {
        if let Some(tag) = normalize_locale_tag(candidate) {
            return Some(tag);
        }
    }
    None
}

/// 解析布尔值配置字符串（支持 `true`/`false`/`1`/`0`/`yes`/`no`/`on`/`off`）。
fn parse_bool_flag(raw: &str) -> Option<bool> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("true")
        || trimmed == "1"
        || trimmed.eq_ignore_ascii_case("yes")
        || trimmed.eq_ignore_ascii_case("on")
        || trimmed.eq_ignore_ascii_case("show")
    {
        Some(true)
    } else if trimmed.eq_ignore_ascii_case("false")
        || trimmed == "0"
        || trimmed.eq_ignore_ascii_case("no")
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed.eq_ignore_ascii_case("hide")
    {
        Some(false)
    } else {
        None
    }
}

/// 解析 `UNBOUND_DATETIME_FORMAT` 环境变量覆写串。
///
/// 支持两类语法（均忽略空白与键名大小写）：
/// 1. 简短预设名：`iso` / `iso8601`、`us` / `en-us`、`gb` / `uk` / `en-gb`、`zh-cn` / `cn`、`de-de` / `de`；
/// 2. 分号或逗号分隔的键值对（如 `locale=en-US;order=ymd;sep=-;pad=true;clock=24;seconds=false`），
///    支持 `locale`、`order`、`sep`、`pad`、`pad_month`、`pad_day`、`clock`、`24h`、`seconds`、
///    `short_date`、`long_date`、`short_time`、`time`。
///
/// 若输入为空或不包含任何有效配置项，返回 `None` 以回退至原生操作系统探测。
#[must_use]
pub fn parse_datetime_format_override(raw: &str) -> Option<PlatformDateTimeFormat> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if !trimmed.contains('=') {
        return match trimmed.to_ascii_lowercase().as_str() {
            "iso" | "iso8601" => Some(PlatformDateTimeFormat::default()),
            "us" | "en-us" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("en-US"))),
            "gb" | "uk" | "en-gb" => {
                Some(PlatformDateTimeFormat::fallback_for_locale(Some("en-GB")))
            }
            "cn" | "zh-cn" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("zh-CN"))),
            "tw" | "zh-tw" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("zh-TW"))),
            "jp" | "ja-jp" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("ja-JP"))),
            "kr" | "ko-kr" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("ko-KR"))),
            "de" | "de-de" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("de-DE"))),
            "fr" | "fr-fr" => Some(PlatformDateTimeFormat::fallback_for_locale(Some("fr-FR"))),
            _ => None,
        };
    }

    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for segment in trimmed.split([';', ',']) {
        let seg = segment.trim();
        if let Some((k, v)) = seg.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !val.is_empty() {
                pairs.push((key, val));
            }
        }
    }
    if pairs.is_empty() {
        return None;
    }

    // 若指定了 `locale`，先按该区域初始化默认基线，再依次应用显式字段覆写。
    let initial_locale = pairs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("locale"))
        .map(|(_, v)| *v);
    let mut format = PlatformDateTimeFormat::fallback_for_locale(initial_locale);

    let mut applied_any = initial_locale.and_then(normalize_locale_tag).is_some();
    let mut explicit_order = false;
    let mut explicit_sep = false;
    let mut explicit_pad_month = false;
    let mut explicit_pad_day = false;
    let mut explicit_clock = false;
    let mut explicit_seconds = false;

    for (key, value) in &pairs {
        if key.eq_ignore_ascii_case("locale") {
            if let Some(tag) = normalize_locale_tag(value) {
                format.locale_tag = Some(tag);
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("order") {
            let parsed = match value.to_ascii_lowercase().as_str() {
                "ymd" => Some(PlatformDateOrder::Ymd),
                "mdy" => Some(PlatformDateOrder::Mdy),
                "dmy" => Some(PlatformDateOrder::Dmy),
                _ => None,
            };
            if let Some(order) = parsed {
                format.date_order = order;
                explicit_order = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("sep") || key.eq_ignore_ascii_case("separator") {
            if let Some(sep) = sanitize_date_separator(value) {
                format.date_separator = sep;
                explicit_sep = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("pad") {
            if let Some(flag) = parse_bool_flag(value) {
                format.pad_month = flag;
                format.pad_day = flag;
                explicit_pad_month = true;
                explicit_pad_day = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("pad_month") {
            if let Some(flag) = parse_bool_flag(value) {
                format.pad_month = flag;
                explicit_pad_month = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("pad_day") {
            if let Some(flag) = parse_bool_flag(value) {
                format.pad_day = flag;
                explicit_pad_day = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("clock") {
            let lower = value.to_ascii_lowercase();
            if lower == "24" || lower == "24h" {
                format.use_24_hour = true;
                explicit_clock = true;
                applied_any = true;
            } else if lower == "12" || lower == "12h" {
                format.use_24_hour = false;
                explicit_clock = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("24h") || key.eq_ignore_ascii_case("use_24_hour") {
            if let Some(flag) = parse_bool_flag(value) {
                format.use_24_hour = flag;
                explicit_clock = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("seconds") || key.eq_ignore_ascii_case("show_seconds") {
            if let Some(flag) = parse_bool_flag(value) {
                format.show_seconds_by_default = flag;
                explicit_seconds = true;
                applied_any = true;
            }
        } else if key.eq_ignore_ascii_case("short_date") {
            format.short_date_pattern = Some((*value).to_owned());
            applied_any = true;
        } else if key.eq_ignore_ascii_case("long_date") {
            format.long_date_pattern = Some((*value).to_owned());
            applied_any = true;
        } else if key.eq_ignore_ascii_case("short_time") {
            format.short_time_pattern = Some((*value).to_owned());
            applied_any = true;
        } else if key.eq_ignore_ascii_case("time") {
            format.time_pattern = Some((*value).to_owned());
            applied_any = true;
        }
    }

    if !applied_any {
        return None;
    }

    // 若用户通过覆写提供了原始模式串但未显式指定对应结构字段，则自动解析补全。
    if let Some(pat) = format.short_date_pattern.as_deref() {
        let parsed = if pat.contains('%') {
            parse_posix_date_pattern(pat)
        } else {
            parse_win32_short_date_pattern(pat)
        };
        if let Some(parsed) = parsed {
            if !explicit_order {
                format.date_order = parsed.order;
            }
            if !explicit_sep && let Some(sep) = parsed.separator {
                format.date_separator = sep;
            }
            if !explicit_pad_month {
                format.pad_month = parsed.pad_month;
            }
            if !explicit_pad_day {
                format.pad_day = parsed.pad_day;
            }
            format.four_digit_year = parsed.four_digit_year;
        }
    }

    let time_source = format
        .short_time_pattern
        .as_deref()
        .or(format.time_pattern.as_deref());
    if let Some(pat) = time_source {
        let parsed = if pat.contains('%') {
            parse_posix_time_pattern(pat)
        } else {
            parse_win32_time_pattern(pat)
        };
        if !explicit_clock && let Some(use_24) = parsed.use_24_hour {
            format.use_24_hour = use_24;
        }
        if let Some(zero_pad) = parsed.zero_pad_hour {
            format.zero_pad_hour = zero_pad;
        } else if explicit_clock {
            format.zero_pad_hour = format.use_24_hour;
        }
        if !explicit_seconds {
            format.show_seconds_by_default = parsed.has_seconds;
        }
    } else if explicit_clock {
        format.zero_pad_hour = format.use_24_hour;
    }

    Some(format)
}

/// 查询当前操作系统的原生日期时间格式快照。
///
/// 优先级：
/// 1. 有效环境变量 `UNBOUND_DATETIME_FORMAT`；
/// 2. 操作系统原生区域日期时间格式探测（Windows `GetLocaleInfoEx` / Unix `LC_TIME` + `nl_langinfo`）；
/// 3. 安全降级至默认 ISO 格式。
#[must_use]
pub fn system_date_time_format() -> PlatformDateTimeFormat {
    if let Ok(raw) = std::env::var("UNBOUND_DATETIME_FORMAT")
        && let Some(overridden) = parse_datetime_format_override(&raw)
    {
        return overridden;
    }

    #[cfg(windows)]
    {
        win32::probe_date_time_format()
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        unix::probe_date_time_format()
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        PlatformDateTimeFormat::fallback_for_locale(
            crate::system_locale::system_locale_tag().as_deref(),
        )
    }
}

/// 将相对 Unix 纪元（`1970-01-01T00:00:00`）的秒数按公历纯算术分解为 [`PlatformDateTimeParts`]。
///
/// 基于 Howard Hinnant `civil_from_days` 算法，支持 1970 年前后大范围日期且无浮点误差。
#[must_use]
pub fn civil_date_time_from_unix_secs(unix_secs: i64) -> Option<PlatformDateTimeParts> {
    const SECS_PER_DAY: i64 = 86_400;
    let days = unix_secs.div_euclid(SECS_PER_DAY);
    let secs_of_day = unix_secs.rem_euclid(SECS_PER_DAY);

    let hour = u8::try_from(secs_of_day / 3_600).ok()?;
    let minute = u8::try_from((secs_of_day % 3_600) / 60).ok()?;
    let second = u8::try_from(secs_of_day % 60).ok()?;

    // Howard Hinnant civil_from_days：以公元 0000-03-01 为纪元偏移 719_468 天。
    let z = days.checked_add(719_468)?;
    let era = z.div_euclid(146_097);
    let doe = u64::try_from(z.rem_euclid(146_097)).ok()?;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = i64::try_from(yoe)
        .ok()?
        .checked_add(era.checked_mul(400)?)?;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = i32::try_from(y.checked_add(i64::from(m <= 2))?).ok()?;
    let month = u8::try_from(m).ok()?;
    let day = u8::try_from(d).ok()?;

    Some(PlatformDateTimeParts {
        year,
        month,
        day,
        hour,
        minute,
        second,
    })
}

/// 将 Unix 时间戳（秒，UTC）按当前操作系统本地时区换算为 [`PlatformDateTimeParts`]。
///
/// 若时间戳超出平台本地时间 API 可表示范围则返回 `None`。
///
/// # 平台边界说明（ADR-0129）
/// 在 Windows 上当前复用 `FileTimeToLocalFileTime` 而不额外引入 `Win32_System_Time` feature，
/// 该 API 套用当前时刻的夏令时（DST）偏移，对跨夏令时季节的历史时间戳可能存在 1 小时偏差；
/// 如后续开启 `Win32_System_Time`，可切换为 `FileTimeToSystemTime` + `SystemTimeToTzSpecificLocalTime`。
#[must_use]
pub fn local_date_time_from_unix_secs(unix_secs: i64) -> Option<PlatformDateTimeParts> {
    #[cfg(windows)]
    {
        win32::local_date_time_from_unix_secs(unix_secs)
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        unix::local_date_time_from_unix_secs(unix_secs)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    {
        civil_date_time_from_unix_secs(unix_secs)
    }
}

/// 读取当前操作系统本地时区的日期与挂钟时间。
#[must_use]
pub fn current_local_date_time() -> PlatformDateTimeParts {
    #[cfg(windows)]
    {
        win32::current_local_date_time()
    }
    #[cfg(not(windows))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};

        let unix_secs = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(dur) => i64::try_from(dur.as_secs()).unwrap_or(0),
            Err(err) => -i64::try_from(err.duration().as_secs()).unwrap_or(0),
        };
        local_date_time_from_unix_secs(unix_secs).unwrap_or(PlatformDateTimeParts {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        })
    }
}

/// 将 UTC Unix 秒数换算为 Windows `FILETIME` 100ns 滴答数（纯逻辑，供跨平台单测验证）。
#[cfg(any(windows, test))]
fn unix_secs_to_filetime_ticks(unix_secs: i64) -> Option<u64> {
    const UNIX_TO_FILETIME_EPOCH_SECS: i64 = 11_644_473_600;
    const TICKS_PER_SEC: u64 = 10_000_000;
    let filetime_secs = unix_secs.checked_add(UNIX_TO_FILETIME_EPOCH_SECS)?;
    let non_neg_secs = u64::try_from(filetime_secs).ok()?;
    non_neg_secs.checked_mul(TICKS_PER_SEC)
}

/// 将 Windows `FILETIME` 100ns 滴答数换算回相对 Unix 纪元的整秒数（纯逻辑，供跨平台单测验证）。
#[cfg(any(windows, test))]
fn filetime_ticks_to_unix_secs(ticks: u64) -> Option<i64> {
    const UNIX_TO_FILETIME_EPOCH_SECS: i64 = 11_644_473_600;
    const TICKS_PER_SEC: u64 = 10_000_000;
    let filetime_secs = i64::try_from(ticks / TICKS_PER_SEC).ok()?;
    filetime_secs.checked_sub(UNIX_TO_FILETIME_EPOCH_SECS)
}

#[cfg(windows)]
mod win32 {
    use ::windows::Win32::Foundation::FILETIME;
    use ::windows::Win32::Globalization::{
        GetLocaleInfoEx, LOCALE_ITIME, LOCALE_SLONGDATE, LOCALE_SNAME, LOCALE_SSHORTDATE,
        LOCALE_SSHORTTIME, LOCALE_STIMEFORMAT,
    };
    use ::windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use ::windows::Win32::System::SystemInformation::GetLocalTime;
    use ::windows::core::PCWSTR;

    use super::{
        PlatformDateTimeFormat, PlatformDateTimeParts, civil_date_time_from_unix_secs,
        filetime_ticks_to_unix_secs, parse_win32_date_time_format, unix_secs_to_filetime_ticks,
    };

    /// 调用 `GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, lctype, ...)` 读取单个 NLS 字符串。
    fn query_user_locale_info(lctype: u32) -> Option<String> {
        // Win32 C 头文件定义 `LOCALE_NAME_USER_DEFAULT = NULL`，即 `PCWSTR::null()`。
        // SAFETY: 首次调用传入 `None` 查询所需 UTF-16 缓冲区长度（含终止 NUL），无内存写入。
        let required = unsafe { GetLocaleInfoEx(PCWSTR::null(), lctype, None) };
        let Ok(required_len) = usize::try_from(required) else {
            return None;
        };
        if required_len <= 1 {
            return None;
        }
        let mut buf = vec![0u16; required_len];
        // SAFETY: `buf` 已分配 `required_len` 个 UTF-16 单元，传入可变切片供 Win32 写入。
        let written = unsafe { GetLocaleInfoEx(PCWSTR::null(), lctype, Some(&mut buf)) };
        let Ok(written_len) = usize::try_from(written) else {
            return None;
        };
        if written_len <= 1 {
            return None;
        }
        let len = written_len.saturating_sub(1).min(buf.len());
        let slice = &buf[..len];
        let end = slice.iter().position(|&u| u == 0).unwrap_or(slice.len());
        let text = String::from_utf16_lossy(&slice[..end]);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    }

    pub(super) fn probe_date_time_format() -> PlatformDateTimeFormat {
        let locale_tag =
            query_user_locale_info(LOCALE_SNAME).or_else(crate::system_locale::system_locale_tag);
        let short_date = query_user_locale_info(LOCALE_SSHORTDATE);
        let long_date = query_user_locale_info(LOCALE_SLONGDATE);
        let short_time = query_user_locale_info(LOCALE_SSHORTTIME);
        let time_format = query_user_locale_info(LOCALE_STIMEFORMAT);
        let itime = query_user_locale_info(LOCALE_ITIME);
        parse_win32_date_time_format(
            locale_tag.as_deref(),
            short_date.as_deref(),
            long_date.as_deref(),
            short_time.as_deref(),
            time_format.as_deref(),
            itime.as_deref(),
        )
    }

    /// 使用 `FileTimeToLocalFileTime` 换算本地时间（注意：套用当前 DST 偏移，对跨 DST 历史时间戳可能差 1 小时）。
    pub(super) fn local_date_time_from_unix_secs(unix_secs: i64) -> Option<PlatformDateTimeParts> {
        let utc_ticks = unix_secs_to_filetime_ticks(unix_secs)?;
        let utc_ft = FILETIME {
            dwLowDateTime: utc_ticks as u32,
            dwHighDateTime: (utc_ticks >> 32) as u32,
        };
        let mut local_ft = FILETIME::default();
        // SAFETY: `utc_ft` 与 `local_ft` 均为栈上有效对齐的 `FILETIME` 实例指针。
        unsafe { FileTimeToLocalFileTime(&raw const utc_ft, &raw mut local_ft) }.ok()?;
        let local_ticks =
            (u64::from(local_ft.dwHighDateTime) << 32) | u64::from(local_ft.dwLowDateTime);
        let local_unix_secs = filetime_ticks_to_unix_secs(local_ticks)?;
        civil_date_time_from_unix_secs(local_unix_secs)
    }

    pub(super) fn current_local_date_time() -> PlatformDateTimeParts {
        // SAFETY: `GetLocalTime` 为无前置条件的纯 Win32 本地时钟读取函数。
        let st = unsafe { GetLocalTime() };
        PlatformDateTimeParts {
            year: i32::from(st.wYear),
            month: u8::try_from(st.wMonth).unwrap_or(1).clamp(1, 12),
            day: u8::try_from(st.wDay).unwrap_or(1).clamp(1, 31),
            hour: u8::try_from(st.wHour).unwrap_or(0).min(23),
            minute: u8::try_from(st.wMinute).unwrap_or(0).min(59),
            second: u8::try_from(st.wSecond).unwrap_or(0).min(59),
        }
    }
}

#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
mod unix {
    use std::ffi::CStr;

    use super::{
        PlatformDateTimeFormat, PlatformDateTimeParts, parse_posix_date_time_format,
        parse_posix_time_locale_env,
    };

    /// RAII 封装 POSIX `locale_t`，确保 `newlocale` 分配的区域句柄在离开作用域时释放。
    struct PosixLocaleGuard(libc::locale_t);

    impl PosixLocaleGuard {
        fn for_env_lc_time() -> Option<Self> {
            // SAFETY: `c""` 为静态 NUL 结尾空串，指示 `newlocale` 按当前 `LC_ALL`/`LC_TIME`/`LANG`
            // 环境变量构造仅覆盖 `LC_TIME_MASK` 的线程安全区域对象，不修改进程全局 locale。
            let loc =
                unsafe { libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), core::ptr::null_mut()) };
            if loc.is_null() { None } else { Some(Self(loc)) }
        }

        fn query(&self, item: libc::nl_item) -> Option<String> {
            // SAFETY: `self.0` 为 `newlocale` 返回的有效 `locale_t`，`nl_langinfo_l` 返回的指针
            // 在 `self.0` 存活期间保持有效且以 NUL 结尾。
            let ptr = unsafe { libc::nl_langinfo_l(item, self.0) };
            c_str_ptr_to_string(ptr.cast_const())
        }
    }

    impl Drop for PosixLocaleGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` 由 `newlocale` 分配且仅在 `Drop` 中释放一次。
            unsafe {
                libc::freelocale(self.0);
            }
        }
    }

    fn c_str_ptr_to_string(ptr: *const libc::c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: 调用方保证非空指针指向由 libc 托管的 NUL 结尾字符串。
        let text = unsafe { CStr::from_ptr(ptr) }.to_string_lossy();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    }

    fn query_global_langinfo(item: libc::nl_item) -> Option<String> {
        // SAFETY: `nl_langinfo` 返回静态存储期 NUL 结尾字符串或空指针，只读安全。
        let ptr = unsafe { libc::nl_langinfo(item) };
        c_str_ptr_to_string(ptr.cast_const())
    }

    pub(super) fn probe_date_time_format() -> PlatformDateTimeFormat {
        let lc_all = std::env::var("LC_ALL").ok();
        let lc_time = std::env::var("LC_TIME").ok();
        let lang = std::env::var("LANG").ok();
        let locale_tag =
            parse_posix_time_locale_env(lc_all.as_deref(), lc_time.as_deref(), lang.as_deref());

        let (d_fmt, t_fmt, t_fmt_ampm) = if let Some(guard) = PosixLocaleGuard::for_env_lc_time() {
            (
                guard.query(libc::D_FMT),
                guard.query(libc::T_FMT),
                guard.query(libc::T_FMT_AMPM),
            )
        } else {
            (
                query_global_langinfo(libc::D_FMT),
                query_global_langinfo(libc::T_FMT),
                query_global_langinfo(libc::T_FMT_AMPM),
            )
        };

        parse_posix_date_time_format(
            locale_tag.as_deref(),
            d_fmt.as_deref(),
            t_fmt.as_deref(),
            t_fmt_ampm.as_deref(),
        )
    }

    pub(super) fn local_date_time_from_unix_secs(unix_secs: i64) -> Option<PlatformDateTimeParts> {
        let raw_time = libc::time_t::try_from(unix_secs).ok()?;
        // SAFETY: `libc::tm` 为纯 C POD 结构体，全零初始化合法。
        let mut out_tm: libc::tm = unsafe { core::mem::zeroed() };
        // SAFETY: `raw_time` 与 `out_tm` 均为栈上有效指针，`localtime_r` 线程安全写入 `out_tm`。
        let res = unsafe { libc::localtime_r(&raw const raw_time, &raw mut out_tm) };
        if res.is_null() {
            return None;
        }
        let year = out_tm.tm_year.checked_add(1900)?;
        let month = u8::try_from(out_tm.tm_mon.checked_add(1)?)
            .ok()?
            .clamp(1, 12);
        let day = u8::try_from(out_tm.tm_mday).ok()?.clamp(1, 31);
        let hour = u8::try_from(out_tm.tm_hour).ok()?.min(23);
        let minute = u8::try_from(out_tm.tm_min).ok()?.min(59);
        // POSIX 允许 `tm_sec == 60` 表示闰秒，钳制到 `59` 保持纯挂钟值域不变量。
        let second = u8::try_from(out_tm.tm_sec).ok()?.min(59);
        Some(PlatformDateTimeParts {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvRestoreGuard {
        key: &'static str,
        previous: Option<String>,
    }

    impl EnvRestoreGuard {
        fn set(key: &'static str, value: &str) -> Self {
            let previous = std::env::var(key).ok();
            // SAFETY: 测试内通过 `ENV_LOCK` 串行化环境变量变更并在作用域结束时还原。
            unsafe {
                std::env::set_var(key, value);
            }
            Self { key, previous }
        }

        fn remove(key: &'static str) -> Self {
            let previous = std::env::var(key).ok();
            // SAFETY: 测试内通过 `ENV_LOCK` 串行化环境变量变更并在作用域结束时还原。
            unsafe {
                std::env::remove_var(key);
            }
            Self { key, previous }
        }
    }

    impl Drop for EnvRestoreGuard {
        fn drop(&mut self) {
            match &self.previous {
                Some(prev) => {
                    // SAFETY: 与 `set` 配对还原进程环境变量，受 `ENV_LOCK` 保护。
                    unsafe {
                        std::env::set_var(self.key, prev);
                    }
                }
                None => {
                    // SAFETY: 与 `set` 配对清理进程环境变量，受 `ENV_LOCK` 保护。
                    unsafe {
                        std::env::remove_var(self.key);
                    }
                }
            }
        }
    }

    #[test]
    fn parse_win32_formats_covers_standard_and_user_customized_patterns() {
        // 美式默认：M/d/yyyy + 12h 无秒
        let us = parse_win32_date_time_format(
            Some("en-US"),
            Some("M/d/yyyy"),
            Some("dddd, MMMM d, yyyy"),
            Some("h:mm tt"),
            Some("h:mm:ss tt"),
            Some("0"),
        );
        assert_eq!(us.locale_tag.as_deref(), Some("en-US"));
        assert_eq!(us.date_order, PlatformDateOrder::Mdy);
        assert_eq!(us.date_separator, "/");
        assert!(!us.pad_month);
        assert!(!us.pad_day);
        assert!(!us.use_24_hour);
        assert!(!us.show_seconds_by_default);

        // 英文区域下用户自定义 ISO 日期 + 24 小时制含秒
        let custom_us = parse_win32_date_time_format(
            Some("en-US"),
            Some("yyyy-MM-dd"),
            Some("dddd, MMMM d, yyyy"),
            Some("HH:mm:ss"),
            Some("HH:mm:ss"),
            Some("1"),
        );
        assert_eq!(custom_us.date_order, PlatformDateOrder::Ymd);
        assert_eq!(custom_us.date_separator, "-");
        assert!(custom_us.pad_month);
        assert!(custom_us.pad_day);
        assert!(custom_us.use_24_hour);
        assert!(custom_us.show_seconds_by_default);

        // 德语点号 DMY + 24h
        let de = parse_win32_date_time_format(
            Some("de-DE"),
            Some("dd.MM.yyyy"),
            Some("dddd, d. MMMM yyyy"),
            Some("HH:mm"),
            Some("HH:mm:ss"),
            Some("1"),
        );
        assert_eq!(de.date_order, PlatformDateOrder::Dmy);
        assert_eq!(de.date_separator, ".");
        assert!(de.pad_month);
        assert!(de.pad_day);
        assert!(de.use_24_hour);
        assert!(!de.show_seconds_by_default);

        // 带单引号字面量与星期前缀 `ddd` 不干扰字段顺序解析
        let quoted = parse_win32_date_time_format(
            Some("zh-CN"),
            Some("ddd yyyy'/'MM'/'dd"),
            None,
            Some("'T'HH:mm"),
            None,
            None,
        );
        assert_eq!(quoted.date_order, PlatformDateOrder::Ymd);
        assert_eq!(quoted.date_separator, "/");
        assert!(quoted.use_24_hour);
        assert!(!quoted.show_seconds_by_default);
    }

    #[test]
    fn parse_win32_and_posix_malformed_patterns_degrade_gracefully_without_panic() {
        // 异常、不完整、未闭合引号、纯非 ASCII 字符均不得 panic，且回退至对应区域默认规则。
        let bad_win = parse_win32_date_time_format(
            Some("de-DE"),
            Some("'unterminated yyyy"),
            Some(""),
            Some("???"),
            Some("%%%"),
            Some("not-a-flag"),
        );
        assert_eq!(bad_win.locale_tag.as_deref(), Some("de-DE"));
        assert_eq!(bad_win.date_order, PlatformDateOrder::Dmy);
        assert_eq!(bad_win.date_separator, ".");
        assert!(bad_win.use_24_hour);

        let bad_posix = parse_posix_date_time_format(
            Some("en_US.UTF-8"),
            Some("%"),
            Some("%999"),
            Some("invalid"),
        );
        assert_eq!(bad_posix.locale_tag.as_deref(), Some("en-US"));
        assert_eq!(bad_posix.date_order, PlatformDateOrder::Mdy);
        assert_eq!(bad_posix.date_separator, "/");
        assert!(!bad_posix.use_24_hour);
    }

    #[test]
    fn parse_posix_formats_covers_common_strftime_patterns() {
        let iso = parse_posix_date_time_format(Some("sv_SE.UTF-8"), Some("%F"), Some("%T"), None);
        assert_eq!(iso.date_order, PlatformDateOrder::Ymd);
        assert_eq!(iso.date_separator, "-");
        assert!(iso.pad_month);
        assert!(iso.pad_day);
        assert!(iso.use_24_hour);
        assert!(iso.show_seconds_by_default);

        let us = parse_posix_date_time_format(
            Some("en_US.UTF-8"),
            Some("%-m/%-d/%Y"),
            Some("%I:%M %p"),
            Some("%r"),
        );
        assert_eq!(us.date_order, PlatformDateOrder::Mdy);
        assert_eq!(us.date_separator, "/");
        assert!(!us.pad_month);
        assert!(!us.pad_day);
        assert!(!us.use_24_hour);
        assert!(!us.show_seconds_by_default);

        let de = parse_posix_date_time_format(
            Some("de_DE.UTF-8"),
            Some("%d.%m.%Y"),
            Some("%H:%M:%S"),
            None,
        );
        assert_eq!(de.date_order, PlatformDateOrder::Dmy);
        assert_eq!(de.date_separator, ".");
        assert!(de.four_digit_year);
        assert!(de.use_24_hour);
        assert!(de.zero_pad_hour);
        assert!(de.show_seconds_by_default);
    }

    #[test]
    fn parse_cjk_date_patterns_rejects_unit_characters_as_symmetric_separator() {
        // glibc Linux 中文/日文 `D_FMT` 为 `%Y年%m月%d日`，不得把 `"年"` 提取为对称分隔符。
        let zh_posix = parse_posix_date_time_format(
            Some("zh_CN.UTF-8"),
            Some("%Y年%m月%d日"),
            Some("%H时%M分%S秒"),
            None,
        );
        assert_eq!(zh_posix.date_order, PlatformDateOrder::Ymd);
        assert_eq!(zh_posix.date_separator, "/");
        assert!(zh_posix.pad_month);
        assert!(zh_posix.pad_day);
        assert!(zh_posix.four_digit_year);
        assert!(zh_posix.use_24_hour);
        assert!(zh_posix.zero_pad_hour);

        // glibc Linux 韩文 `D_FMT` 为 `%Y년 %m월 %d일`，回退至韩语默认分隔符 `"-"`。
        let ko_posix = parse_posix_date_time_format(
            Some("ko_KR.UTF-8"),
            Some("%Y년 %m월 %d일"),
            Some("%p %l:%M:%S"),
            None,
        );
        assert_eq!(ko_posix.date_order, PlatformDateOrder::Ymd);
        assert_eq!(ko_posix.date_separator, "-");
        assert!(!ko_posix.use_24_hour);
        assert!(!ko_posix.zero_pad_hour);

        // Win32 中文日期模式 `yyyy年M月d日` 同样不得把 `"年"` 误作对称分隔符。
        let zh_win = parse_win32_date_time_format(
            Some("zh-CN"),
            Some("yyyy年M月d日"),
            None,
            Some("H:mm"),
            None,
            Some("1"),
        );
        assert_eq!(zh_win.date_order, PlatformDateOrder::Ymd);
        assert_eq!(zh_win.date_separator, "/");
        assert!(!zh_win.pad_month);
        assert!(!zh_win.pad_day);
        assert!(zh_win.four_digit_year);
        assert!(zh_win.use_24_hour);
        assert!(!zh_win.zero_pad_hour);

        // 校验与 `unbound-theme` 对齐的区域回退默认值（zh-TW 12h、ko-KR `-`、zh-CN 不补零）。
        let tw = PlatformDateTimeFormat::fallback_for_locale(Some("zh-TW"));
        assert!(!tw.use_24_hour);
        assert!(!tw.zero_pad_hour);
        assert!(!tw.pad_month);
        assert!(!tw.pad_day);
        let ko = PlatformDateTimeFormat::fallback_for_locale(Some("ko-KR"));
        assert_eq!(ko.date_separator, "-");
        assert!(!ko.use_24_hour);
    }

    #[test]
    fn unbound_datetime_format_env_override_takes_highest_priority() {
        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        {
            let _guard = EnvRestoreGuard::set(
                "UNBOUND_DATETIME_FORMAT",
                "locale=de_DE;order=ymd;sep=-;pad_month=true;pad_day=false;clock=12h;seconds=true",
            );
            let fmt = system_date_time_format();
            assert_eq!(fmt.locale_tag.as_deref(), Some("de-DE"));
            assert_eq!(fmt.date_order, PlatformDateOrder::Ymd);
            assert_eq!(fmt.date_separator, "-");
            assert!(fmt.pad_month);
            assert!(!fmt.pad_day);
            assert!(!fmt.use_24_hour);
            assert!(fmt.show_seconds_by_default);
        }

        {
            let _guard = EnvRestoreGuard::set("UNBOUND_DATETIME_FORMAT", "iso8601");
            let fmt = system_date_time_format();
            assert_eq!(fmt.date_order, PlatformDateOrder::Ymd);
            assert_eq!(fmt.date_separator, "-");
            assert!(fmt.use_24_hour);
        }

        // 无效或空覆写应安全回退至原生后端，不 panic。
        {
            let _unset = EnvRestoreGuard::remove("UNBOUND_DATETIME_FORMAT");
            let baseline = system_date_time_format();
            let _invalid = EnvRestoreGuard::set("UNBOUND_DATETIME_FORMAT", "   ");
            assert_eq!(system_date_time_format(), baseline);
        }
    }

    #[test]
    fn civil_and_filetime_helpers_match_known_reference_timestamps() {
        // 1970-01-01 00:00:00 UTC
        assert_eq!(
            civil_date_time_from_unix_secs(0),
            Some(PlatformDateTimeParts {
                year: 1970,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
            })
        );
        // 2024-02-29 23:59:59 UTC（闰年闰日边界）
        assert_eq!(
            civil_date_time_from_unix_secs(1_709_251_199),
            Some(PlatformDateTimeParts {
                year: 2024,
                month: 2,
                day: 29,
                hour: 23,
                minute: 59,
                second: 59,
            })
        );
        // 1969-12-31 23:59:59 UTC（负 Unix 时间戳）
        assert_eq!(
            civil_date_time_from_unix_secs(-1),
            Some(PlatformDateTimeParts {
                year: 1969,
                month: 12,
                day: 31,
                hour: 23,
                minute: 59,
                second: 59,
            })
        );

        // FILETIME 往返校验
        let sample_secs = 1_765_872_470_i64;
        let ticks = unix_secs_to_filetime_ticks(sample_secs).expect("valid filetime ticks");
        assert_eq!(filetime_ticks_to_unix_secs(ticks), Some(sample_secs));
    }

    #[test]
    fn local_date_time_conversion_and_current_clock_return_valid_ranges() {
        let now = current_local_date_time();
        assert!((1970..=9999).contains(&now.year));
        assert!((1..=12).contains(&now.month));
        assert!((1..=31).contains(&now.day));
        assert!(now.hour <= 23);
        assert!(now.minute <= 59);
        assert!(now.second <= 59);

        // 2026-06-15 12:34:56 UTC 无论处于何种本地时区，年份与分钟/秒均落在有效区间。
        let converted = local_date_time_from_unix_secs(1_781_526_896).expect("valid timestamp");
        assert_eq!(converted.year, 2026);
        assert_eq!(converted.month, 6);
        assert!((14..=16).contains(&converted.day));
        assert!(converted.hour <= 23);
        assert!(converted.minute <= 59);
        assert_eq!(converted.second, 56);
    }
}
