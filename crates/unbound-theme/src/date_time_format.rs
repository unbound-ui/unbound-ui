//! lang-allow: 多语种日期时间格式本地化月名、星期名与上午下午标签
//! 四维正交日期时间显示格式模型、系统格式快照与全语种统一格式器。
//!
//! 本模块位于 `unbound-theme` 公共底层 crate，保持零第三方时间库依赖、零平台 API 依赖与
//! 零磁盘 I/O（ADR-0062），向 `unbound-app`、`unbound-settings`、`unbound-widgets`、
//! `unbound-updater-ui` 及下游桌面应用提供单一事实源：
//! - [`DateTimeFormatSettings`]：四维正交纯数据设置模型（区域格式策略、11 个日期预设、
//!   12/24 小时制、秒数显隐），全部支持 `#[serde(default)]` 向后兼容反序列化；
//! - [`SystemDateTimeFormat`]：由上层从 `unbound-platform` 注入的操作系统原生格式快照；
//! - [`ResolvedDateTimeFormat`]：结合用户设置、应用语种与系统快照解析出的生效格式及
//!   确定性 `u64` 指纹（供 `MemoContextStamp` 实现 O(1) 缓存失效）；
//! - [`CalendarDate`] / [`WallTime`] / [`DateTimeParts`]：轻量纯值日期时间类型、
//!   Howard Hinnant 公历星期计算与零切片 RFC3339/ISO-8601 解析器；
//! - [`DateTimeFormatter`]：穷尽覆盖 [`Locale`] 全部 7 个变体的统一日期时间格式器；
//! - [`global_date_time_format`] / [`set_global_date_time_format`]：镜像 `locale.rs` 的
//!   全局生效格式读写接口。

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::Locale;

// ---------------------------------------------------------------------------
// 四维正交设置模型
// ---------------------------------------------------------------------------

/// 日期与时间格式的区域解析策略。
///
/// 控制月份名、星期名、AM/PM 本地化语言，以及各格式维度设为 `System` 时的解析基线。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateTimeRegionPolicy {
    /// 跟随操作系统原生区域与自定义格式快照（默认）。
    #[default]
    FollowSystem,
    /// 跟随当前激活的应用显示语言习惯。
    FollowAppLanguage,
}

impl DateTimeRegionPolicy {
    /// 全部区域格式策略列表（供设置页下拉选项遍历）。
    pub const ALL: [Self; 2] = [Self::FollowSystem, Self::FollowAppLanguage];

    /// 返回策略在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::FollowSystem => 0,
            Self::FollowAppLanguage => 1,
        }
    }

    /// 按索引还原 [`DateTimeRegionPolicy`]，越界时回退至默认 [`Self::FollowSystem`]。
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::FollowAppLanguage,
            _ => Self::FollowSystem,
        }
    }
}

/// 日期显示格式预设（共 11 个预设）。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateFormatPreference {
    /// 跟随区域策略解析（`FollowSystem` 走 OS 快照，`FollowAppLanguage` 走应用语种习惯，默认）。
    #[default]
    System,
    /// ISO 8601 标准格式（`YYYY-MM-DD`，如 `2026-12-16`）。
    Iso8601,
    /// 年/月/日斜杠格式（`YYYY/MM/DD`，如 `2026/12/16`）。
    YmdSlash,
    /// 年.月.日点号格式（`YYYY.MM.DD`，如 `2026.12.16`）。
    YmdDot,
    /// 月/日/年斜杠格式（`MM/DD/YYYY`，如 `12/16/2026`）。
    MdySlash,
    /// 日/月/年斜杠格式（`DD/MM/YYYY`，如 `16/12/2026`）。
    DmySlash,
    /// 日.月.年点号格式（`DD.MM.YYYY`，如 `16.12.2026`）。
    DmyDot,
    /// 日-月-年短横线格式（`DD-MM-YYYY`，如 `16-12-2026`）。
    DmyDash,
    /// 本地化紧凑短日期（随生效语种区域习惯展示）。
    LocalizedShort,
    /// 本地化中日期（含本地化月名缩写，如 `Dec 16, 2026` / `2026年12月16日`）。
    LocalizedMedium,
    /// 本地化长日期（含本地化完整星期与月名，如 `Wednesday, December 16, 2026`）。
    LocalizedLong,
}

impl DateFormatPreference {
    /// 全部 11 个日期格式预设列表（供设置页遍历与矩阵测试）。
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

    /// 返回预设在 [`Self::ALL`] 中的稳定索引。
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

    /// 按索引还原 [`DateFormatPreference`]，越界时回退至默认 [`Self::System`]。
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

/// 时间小时制偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeClockPreference {
    /// 跟随区域策略解析（默认）。
    #[default]
    System,
    /// 强制 24 小时制（如 `14:30`）。
    Hour24,
    /// 强制 12 小时制（如 `2:30 PM` / `下午2:30`）。
    Hour12,
}

impl TimeClockPreference {
    /// 全部小时制选项列表。
    pub const ALL: [Self; 3] = [Self::System, Self::Hour24, Self::Hour12];

    /// 返回选项在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Hour24 => 1,
            Self::Hour12 => 2,
        }
    }

    /// 按索引还原 [`TimeClockPreference`]，越界时回退至默认 [`Self::System`]。
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Hour24,
            2 => Self::Hour12,
            _ => Self::System,
        }
    }
}

/// 时间秒数显示偏好。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TimeSecondsPreference {
    /// 跟随区域策略解析（默认）。
    #[default]
    System,
    /// 始终显示秒数（如 `14:30:05`）。
    Show,
    /// 始终隐藏秒数（如 `14:30`）。
    Hide,
}

impl TimeSecondsPreference {
    /// 全部秒数显示选项列表。
    pub const ALL: [Self; 3] = [Self::System, Self::Show, Self::Hide];

    /// 返回选项在 [`Self::ALL`] 中的稳定索引。
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::Show => 1,
            Self::Hide => 2,
        }
    }

    /// 按索引还原 [`TimeSecondsPreference`]，越界时回退至默认 [`Self::System`]。
    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Show,
            2 => Self::Hide,
            _ => Self::System,
        }
    }
}

/// 调用方在特定 UI 场景下对秒数显隐的局部覆写策略。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum SecondsOverride {
    /// 遵循用户的全局秒数显示偏好（默认）。
    #[default]
    FollowPreference,
    /// 强制显示秒数（如实时日志时间戳、精确时钟）。
    ForceShow,
    /// 强制隐藏秒数（如紧凑型时间徽标或列表副标题）。
    ForceHide,
}

/// 四维正交日期与时间显示格式设置（纯数据、无损向后兼容序列化）。
///
/// 正交优先级规则：
/// - `date_format`、`clock_format`、`seconds_display` 任一维度显式选定非 `System` 值时，
///   立即覆写对应维度的输出；
/// - 仅当某维度为 `System` 时，才由 `region_policy` 驱动解析基线。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct DateTimeFormatSettings {
    /// 区域格式解析策略（跟随系统 / 跟随应用语言）。
    pub region_policy: DateTimeRegionPolicy,
    /// 日期显示格式预设（11 预设）。
    pub date_format: DateFormatPreference,
    /// 时间 12/24 小时制偏好。
    pub clock_format: TimeClockPreference,
    /// 秒数显隐偏好。
    pub seconds_display: TimeSecondsPreference,
}

// ---------------------------------------------------------------------------
// 系统格式快照与已解析格式
// ---------------------------------------------------------------------------

/// 日期中「年、月、日」三部分的排列顺序。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateComponentOrder {
    /// 年-月-日（如 `2026-12-16`，ISO / 中日韩习惯）。
    #[default]
    YearMonthDay,
    /// 月/日/年（如 `12/16/2026`，美国习惯）。
    MonthDayYear,
    /// 日.月.年 / 日/月/年（如 `16.12.2026`，德法欧陆习惯）。
    DayMonthYear,
}

/// 操作系统原生日期与时间格式的结构化只读快照。
///
/// 由 `unbound-platform` 在平台层零磁盘 I/O 探测后经运行时注入 `unbound-theme`，
/// 确保 `unbound-theme` 保持零平台依赖。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SystemDateTimeFormat {
    /// 系统源区域标签（如 `"en-US"`、`"zh-CN"`、`"de-DE"`），为空时视为未知。
    pub locale_tag: String,
    /// 系统短日期的年月日排列顺序。
    pub date_order: DateComponentOrder,
    /// 系统短日期分隔符（如 `"/"`、`"-"`、`"."`）。
    pub date_separator: String,
    /// 系统短日期月/日字段是否默认补零（`01` 对比 `1`）。
    pub zero_pad_date: bool,
    /// 系统短日期是否使用 4 位完整年份（`true` 为 `YYYY`，`false` 为 `YY`）。
    pub four_digit_year: bool,
    /// 系统原始短日期模式串（可选，用于诊断与预览来源说明）。
    pub short_date_pattern: Option<String>,
    /// 系统原始长日期模式串（可选，用于诊断与预览来源说明）。
    pub long_date_pattern: Option<String>,
    /// 系统默认是否采用 24 小时制。
    pub use_24_hour: bool,
    /// 系统默认时间格式是否包含秒数。
    pub show_seconds: bool,
    /// 系统默认小时字段是否补零（24 小时制通常补零，12 小时制通常不补零）。
    pub zero_pad_hour: bool,
}

impl Default for SystemDateTimeFormat {
    fn default() -> Self {
        Self::from_locale(Locale::EnUs)
    }
}

impl SystemDateTimeFormat {
    /// 按内置 [`Locale`] 的典型区域习惯构造默认系统格式快照。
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

    /// 将快照中的 `locale_tag` 映射为最匹配的内置 [`Locale`]（无法识别时回退至 [`Locale::EnUs`]）。
    #[must_use]
    pub fn resolved_locale(&self) -> Locale {
        Locale::from_tag(&self.locale_tag)
    }

    /// 计算该系统快照的确定性 64 位 FNV-1a 指纹。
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

/// 已解析生效的日期与时间格式状态（含预计算的确定性 `u64` 指纹）。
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
    /// 结合用户四维设置、当前激活的应用语种与操作系统格式快照，解析最终生效格式。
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

    /// 便捷构造函数：直接按指定 [`Locale`] 的区域习惯构造生效格式。
    #[must_use]
    pub fn from_locale(locale: Locale) -> Self {
        let settings = DateTimeFormatSettings {
            region_policy: DateTimeRegionPolicy::FollowAppLanguage,
            ..DateTimeFormatSettings::default()
        };
        Self::resolve(settings, locale, SystemDateTimeFormat::from_locale(locale))
    }

    /// 返回用户原始四维格式设置。
    #[must_use]
    pub const fn settings(&self) -> DateTimeFormatSettings {
        self.settings
    }

    /// 返回当前生效的本地化语种（决定月名、星期名、AM/PM 与本地化日期文案）。
    #[must_use]
    pub const fn effective_locale(&self) -> Locale {
        self.effective_locale
    }

    /// 返回注入的操作系统原生格式快照。
    #[must_use]
    pub const fn system_snapshot(&self) -> &SystemDateTimeFormat {
        &self.system_snapshot
    }

    /// 返回实际用于 `System` 维度解析的基线快照。
    #[must_use]
    pub const fn baseline_snapshot(&self) -> &SystemDateTimeFormat {
        &self.baseline
    }

    /// 当前生效时间制式是否为 24 小时制。
    #[must_use]
    pub const fn use_24_hour(&self) -> bool {
        self.use_24_hour
    }

    /// 当前生效时间格式的小时部分是否补零。
    #[must_use]
    pub const fn zero_pad_hour(&self) -> bool {
        self.zero_pad_hour
    }

    /// 当前默认配置下是否显示秒数。
    #[must_use]
    pub const fn show_seconds(&self) -> bool {
        self.show_seconds
    }

    /// 结合场景级 [`SecondsOverride`] 解析最终是否应显示秒数。
    #[must_use]
    pub const fn effective_show_seconds(&self, seconds_override: SecondsOverride) -> bool {
        match seconds_override {
            SecondsOverride::FollowPreference => self.show_seconds,
            SecondsOverride::ForceShow => true,
            SecondsOverride::ForceHide => false,
        }
    }

    /// 推导当前生效日期格式对应的年月日排列顺序（可供日期滚轮等控件自动排布列序）。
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

    /// 返回确定性 64 位指纹；任一影响显示的维度或系统快照变化均产出不同指纹。
    #[must_use]
    pub const fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// 基于当前生效状态构造对应的 [`DateTimeFormatter`]。
    #[must_use]
    pub fn formatter(&self) -> DateTimeFormatter {
        DateTimeFormatter::new(self.clone())
    }
}

/// 返回指定语种默认的年月日排列顺序。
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

/// 确定性 64 位 FNV-1a 哈希器（跨版本、跨进程恒定）。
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

/// 计算 [`ResolvedDateTimeFormat`] 的确定性 `u64` 指纹。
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

// ---------------------------------------------------------------------------
// 轻量纯值日期时间类型、公历星期计算与零切片 RFC3339/ISO-8601 解析器
// ---------------------------------------------------------------------------

/// 星期枚举（星期日为 0，与公历常见索引一致）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Weekday {
    /// 星期日。
    Sunday = 0,
    /// 星期一。
    Monday = 1,
    /// 星期二。
    Tuesday = 2,
    /// 星期三。
    Wednesday = 3,
    /// 星期四。
    Thursday = 4,
    /// 星期五。
    Friday = 5,
    /// 星期六。
    Saturday = 6,
}

impl Weekday {
    /// 全部 7 个星期枚举值（自星期日起）。
    pub const ALL: [Self; 7] = [
        Self::Sunday,
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
    ];

    /// 返回自星期日起算的 `0..=6` 稳定索引。
    #[must_use]
    pub const fn index_sun0(self) -> usize {
        self as usize
    }

    /// 从 `0..=6`（星期日为 0）还原 [`Weekday`]，越界自动取模收敛。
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

/// 轻量纯值公历日期（年、月、日）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CalendarDate {
    /// 公历年份（支持任意 `i32` 公历年份）。
    pub year: i32,
    /// 月份（`1..=12`）。
    pub month: u8,
    /// 日期（`1..=31`）。
    pub day: u8,
}

impl CalendarDate {
    /// 校验年月日合法性后构造 [`CalendarDate`]；非法日期返回 `None`。
    #[must_use]
    pub const fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        let candidate = Self { year, month, day };
        if candidate.is_valid() {
            Some(candidate)
        } else {
            None
        }
    }

    /// 判断指定公历年份是否为闰年（含世纪年规则：`400` 倍数为闰年，其余 `100` 倍数为平年）。
    #[must_use]
    pub const fn is_leap_year(year: i32) -> bool {
        (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
    }

    /// 返回指定公历年月的当月总天数；月份不在 `1..=12` 范围内返回 `0`。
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

    /// 检查当前日期是否为合法公历日期。
    #[must_use]
    pub const fn is_valid(self) -> bool {
        let max_day = Self::days_in_month(self.year, self.month);
        max_day > 0 && self.day >= 1 && self.day <= max_day
    }

    /// 使用 Howard Hinnant 公历序日算法计算当前日期相对 Unix 纪元 `1970-01-01` 的天数偏移。
    #[must_use]
    pub const fn days_since_unix_epoch(self) -> i64 {
        days_from_civil(self.year, self.month, self.day)
    }

    /// 计算当前公历日期对应的星期（基于 Howard Hinnant 算法，正确覆盖闰年与世纪年）。
    #[must_use]
    pub const fn weekday(self) -> Weekday {
        // 1970-01-01 为星期四（索引 4）。
        let days = self.days_since_unix_epoch();
        let sun0 = (days + 4).rem_euclid(7) as u8;
        Weekday::from_sun0(sun0)
    }
}

/// Howard Hinnant 公历序日算法：将合法公历年月日转换为相对 `1970-01-01` 的有符号天数。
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

/// 轻量纯值挂钟时间（时、分、秒）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WallTime {
    /// 小时（`0..=23`）。
    pub hour: u8,
    /// 分钟（`0..=59`）。
    pub minute: u8,
    /// 秒数（`0..=59`）。
    pub second: u8,
}

impl WallTime {
    /// 校验时分秒合法性后构造 [`WallTime`]；越界返回 `None`。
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

    /// 检查当前挂钟时间是否合法（`hour <= 23`、`minute <= 59`、`second <= 59`）。
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.hour <= 23 && self.minute <= 59 && self.second <= 59
    }
}

/// 轻量纯值日期与时间组合。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DateTimeParts {
    /// 日期部分。
    pub date: CalendarDate,
    /// 时间部分。
    pub time: WallTime,
}

impl DateTimeParts {
    /// 由日期与时间构造 [`DateTimeParts`]。
    #[must_use]
    pub const fn new(date: CalendarDate, time: WallTime) -> Self {
        Self { date, time }
    }

    /// 校验并由年月日时分秒构造 [`DateTimeParts`]；任一字段非法返回 `None`。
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

    /// 按 UTC 解释当前日期时间并换算为 Unix 秒级时间戳。
    #[must_use]
    pub const fn to_unix_secs_utc(self) -> i64 {
        self.date.days_since_unix_epoch() * 86_400
            + self.time.hour as i64 * 3_600
            + self.time.minute as i64 * 60
            + self.time.second as i64
    }
}

/// RFC3339 / ISO-8601 解析结果（保留解析出的日期时间及可选时区偏移秒数）。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParsedRfc3339 {
    /// 解析出的日期与挂钟时间（保持输入串中的原时区壁钟值）。
    pub parts: DateTimeParts,
    /// 可选时区偏移（相对 UTC 的有符号秒数，如 `Z` 为 `Some(0)`，`+08:00` 为 `Some(28800)`）。
    pub offset_secs: Option<i32>,
}

impl ParsedRfc3339 {
    /// 当输入串包含显式时区偏移（`Z` 或 `±HH:MM`）时，换算为对应的 UTC Unix 秒级时间戳。
    #[must_use]
    pub const fn unix_secs(self) -> Option<i64> {
        let Some(offset) = self.offset_secs else {
            return None;
        };
        Some(self.parts.to_unix_secs_utc() - offset as i64)
    }
}

/// 零字符串切片、零 panic 的只读字节游标（用于解析 RFC3339 / ISO-8601）。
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

/// 从字节游标读取并校验 `YYYY-MM-DD` 日期部分。
fn parse_date_from_cursor(cursor: &mut ByteCursor<'_>) -> Option<CalendarDate> {
    let year = cursor.take_digits_u32(4)? as i32;
    cursor.expect_byte(b'-')?;
    let month = cursor.take_digits_u32(2)? as u8;
    cursor.expect_byte(b'-')?;
    let day = cursor.take_digits_u32(2)? as u8;
    CalendarDate::new(year, month, day)
}

/// 解析纯 ISO-8601 日期字符串（`YYYY-MM-DD`，允许首尾空白），零字符串切片且零 panic。
#[must_use]
pub fn parse_iso8601_date(input: &str) -> Option<CalendarDate> {
    let mut cursor = ByteCursor::new(input.trim());
    let date = parse_date_from_cursor(&mut cursor)?;
    if cursor.is_empty() { Some(date) } else { None }
}

/// 解析 RFC3339 / ISO-8601 日期时间字符串，零字符串切片且零 panic。
///
/// 支持：
/// - `YYYY-MM-DDTHH:MM:SSZ`、`YYYY-MM-DDtHH:MM:SSz`、`YYYY-MM-DD HH:MM:SS+08:00`；
/// - 可选秒数（`YYYY-MM-DDTHH:MMZ` 默认秒为 `0`）；
/// - 可选小数秒（如 `.123`、`.123456789`，至少 1 位 ASCII 数字）；
/// - 可选时区偏移（`Z`/`z`、`±HH:MM` 或 `±HHMM`；缺省时 `offset_secs` 为 `None`）。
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

    // 跳过可选小数秒部分（小数点后至少需包含 1 位 ASCII 数字）。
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

// ---------------------------------------------------------------------------
// 全 7 语种本地化数据表与统一格式器
// ---------------------------------------------------------------------------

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

/// 返回指定语种与月份（`1..=12`，越界时饱和截断）的本地化短月名。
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

/// 返回指定语种与月份（`1..=12`，越界时饱和截断）的本地化长月名。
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

/// 返回指定语种与星期的本地化短星期名。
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

/// 返回指定语种与星期的本地化长星期名。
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

/// 返回指定语种的本地化 `(AM, PM)` 标签对。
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

/// 全语种统一日期与时间格式器（零外部依赖、覆盖 [`Locale`] 全部 7 个变体）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateTimeFormatter {
    resolved: ResolvedDateTimeFormat,
}

impl DateTimeFormatter {
    /// 基于已解析的 [`ResolvedDateTimeFormat`] 创建格式器。
    #[must_use]
    pub const fn new(resolved: ResolvedDateTimeFormat) -> Self {
        Self { resolved }
    }

    /// 读取全局当前生效格式并创建格式器。
    #[must_use]
    pub fn from_global() -> Self {
        Self::new(global_date_time_format())
    }

    /// 返回当前格式器持有的已解析格式状态。
    #[must_use]
    pub const fn resolved(&self) -> &ResolvedDateTimeFormat {
        &self.resolved
    }

    /// 格式化日期为人类可读字符串。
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

    /// 格式化挂钟时间为人类可读字符串（支持场景级 [`SecondsOverride`]）。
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

        // 单次预分配写入最终字符串，避免 12 小时制格式化产生二次临时 String 分配。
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

    /// 格式化完整日期与时间。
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

    /// 格式化日期区间；若起止日期相同，仅输出单日格式。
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

/// 向目标缓冲写入 `HH:MM` 或 `HH:MM:SS` 时钟数字部分（零额外堆分配）。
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

/// 零堆分配 4 位年份格式化适配器（负年份保留前导负号并对绝对值补零至 4 位，如 `-1` -> `"-0001"`）。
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

/// 构造零堆分配 4 位年份格式化适配器。
#[inline]
const fn format_year_4(year: i32) -> Year4 {
    Year4(year)
}

/// 按系统基线快照格式化数字短日期（分隔符为空时安全回退至 `"-"`，单次预分配零中间 String）。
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

/// 按指定语种格式化本地化紧凑短日期。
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

/// 按指定语种格式化本地化中日期（含月名缩写或汉字年月日）。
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

/// 按指定语种格式化本地化长日期（含完整星期名与月名）。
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

// ---------------------------------------------------------------------------
// 全局生效格式状态（镜像 locale.rs 范式）
// ---------------------------------------------------------------------------

static GLOBAL_DATE_TIME_FORMAT: OnceLock<RwLock<ResolvedDateTimeFormat>> = OnceLock::new();
static GLOBAL_DATE_TIME_FORMAT_INITIALIZED: AtomicBool = AtomicBool::new(false);

fn global_store() -> &'static RwLock<ResolvedDateTimeFormat> {
    GLOBAL_DATE_TIME_FORMAT.get_or_init(|| RwLock::new(ResolvedDateTimeFormat::default()))
}

/// 返回全局日期时间格式是否已通过 [`set_global_date_time_format`] 显式同步初始化。
#[must_use]
pub fn is_global_date_time_format_initialized() -> bool {
    GLOBAL_DATE_TIME_FORMAT_INITIALIZED.load(Ordering::Acquire)
}

/// 获取全局当前生效的已解析日期时间格式状态。
#[must_use]
pub fn global_date_time_format() -> ResolvedDateTimeFormat {
    global_store()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// 更新全局当前生效的已解析日期时间格式状态。
pub fn set_global_date_time_format(resolved: ResolvedDateTimeFormat) {
    let mut guard = global_store()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = resolved;
    GLOBAL_DATE_TIME_FORMAT_INITIALIZED.store(true, Ordering::Release);
}

/// 快速获取全局当前生效日期时间格式的确定性 `u64` 指纹。
#[must_use]
pub fn global_date_time_format_fingerprint() -> u64 {
    global_store()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .fingerprint()
}

// ---------------------------------------------------------------------------
// 单元测试
// ---------------------------------------------------------------------------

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
        // 系统为 en-US（12 小时制、不显示秒、MDY），应用语言为 zh-CN（24 小时制、YMD）。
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

        // 切换为 FollowAppLanguage 且其余为 System 时，应按 zh-CN 习惯解析（24h、YMD、中文文案）。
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

        // 非法或畸形输入必须返回 None，严禁 panic。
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
