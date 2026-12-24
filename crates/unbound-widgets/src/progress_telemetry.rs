//! 通用无状态进度遥测原语与格式化工具（`#2833`）。
//!
//! 统一封装异步长任务（如数据迁移、迁移撤销、文件同步、下载安装等）的：
//! - 已用时长（`elapsed`）
//! - 指数滑动平均速率（`smoothed_rate_per_sec`）
//! - 当前/总量进度（`current / total`）
//! - 预计剩余时间（`eta`），在不可估算时统一显式展示占位符 [`ETA_UNAVAILABLE`]（`"—"`），
//!   严禁静默留空或输出无意义猜测值。

use std::time::{Duration, Instant};

/// 不可估算 ETA 或速率时统一显示的显式占位符。
pub const ETA_UNAVAILABLE: &str = "—";

/// 进度遥测计数单位。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressUnit {
    /// 通用条目（如文件、记录、步骤）。
    #[default]
    Items,
    /// 字节数（自动按 B / KB / MB / GB 格式化）。
    Bytes,
}

/// 异步任务的纯内存进度遥测计算器（基于单调时钟 `Instant` 与 EMA 平滑速率）。
#[derive(Clone, Debug)]
pub struct ProgressTelemetry {
    started_at: Instant,
    last_sample_at: Instant,
    last_current: u64,
    current: u64,
    total: Option<u64>,
    unit: ProgressUnit,
    smoothed_rate_per_sec: Option<f64>,
    ema_alpha: f64,
}

impl ProgressTelemetry {
    /// 以当前单调时钟创建新的进度遥测实例。
    #[must_use]
    pub fn start(total: Option<u64>, unit: ProgressUnit) -> Self {
        Self::start_at(Instant::now(), total, unit)
    }

    /// 以显式起始单调时钟创建新的进度遥测实例（便于确定性单元测试）。
    #[must_use]
    pub fn start_at(now: Instant, total: Option<u64>, unit: ProgressUnit) -> Self {
        Self {
            started_at: now,
            last_sample_at: now,
            last_current: 0,
            current: 0,
            total,
            unit,
            smoothed_rate_per_sec: None,
            ema_alpha: 0.30,
        }
    }

    /// 设置总量（支持任务进入执行阶段后动态得知准确总量）。
    pub fn set_total(&mut self, total: Option<u64>) {
        self.total = total;
    }

    /// 以当前单调时钟记录最新进度计数。
    pub fn update(&mut self, current: u64) {
        self.update_at(Instant::now(), current);
    }

    /// 以显式单调时钟记录最新进度计数并刷新 EMA 平滑速率。
    pub fn update_at(&mut self, now: Instant, current: u64) {
        let dt = now
            .saturating_duration_since(self.last_sample_at)
            .as_secs_f64();
        let delta = current.saturating_sub(self.last_current);
        if dt >= 0.05 && delta > 0 {
            let inst_rate = delta as f64 / dt;
            self.smoothed_rate_per_sec = Some(match self.smoothed_rate_per_sec {
                Some(prev) => self.ema_alpha * inst_rate + (1.0 - self.ema_alpha) * prev,
                None => inst_rate,
            });
            self.last_sample_at = now;
            self.last_current = current;
        }
        self.current = current;
    }

    /// 基于当前单调时钟生成只读遥测快照。
    #[must_use]
    pub fn snapshot(&self) -> ProgressTelemetrySnapshot {
        self.snapshot_at(Instant::now())
    }

    /// 基于指定单调时钟生成只读遥测快照。
    #[must_use]
    pub fn snapshot_at(&self, now: Instant) -> ProgressTelemetrySnapshot {
        let elapsed = now.saturating_duration_since(self.started_at);
        let rate = self
            .smoothed_rate_per_sec
            .filter(|r| r.is_finite() && *r > 0.0001);
        let eta = match (self.total, rate) {
            (Some(total), Some(r)) if total > self.current => {
                let remaining = (total - self.current) as f64;
                let secs = remaining / r;
                if secs.is_finite() && (0.0..=86_400.0 * 30.0).contains(&secs) {
                    Some(Duration::from_secs_f64(secs))
                } else {
                    None
                }
            }
            (Some(total), _) if total > 0 && self.current >= total => Some(Duration::ZERO),
            _ => None,
        };
        let fraction = match self.total {
            Some(total) if total > 0 => {
                Some((self.current as f64 / total as f64).clamp(0.0, 1.0) as f32)
            }
            _ => None,
        };
        ProgressTelemetrySnapshot {
            elapsed,
            eta,
            rate_per_sec: rate,
            current: self.current,
            total: self.total,
            unit: self.unit,
            fraction,
        }
    }
}

/// 不可变进度遥测快照（可直接用于 UI 展示与跨线程传递）。
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressTelemetrySnapshot {
    /// 已用时长。
    pub elapsed: Duration,
    /// 预计剩余时长（不可估算时为 `None`，格式化为 [`ETA_UNAVAILABLE`]）。
    pub eta: Option<Duration>,
    /// 平滑速率（单位/秒；未形成有效采样时为 `None`）。
    pub rate_per_sec: Option<f64>,
    /// 当前已完成计数。
    pub current: u64,
    /// 总计数（不确定任务为 `None`）。
    pub total: Option<u64>,
    /// 计数单位。
    pub unit: ProgressUnit,
    /// 归一化进度 `[0.0, 1.0]`（不确定任务为 `None`）。
    pub fraction: Option<f32>,
}

impl ProgressTelemetrySnapshot {
    /// 构造刚启动时的乐观初始遥测快照（`elapsed = 00:00`、`eta = —`、`rate = —`）。
    #[must_use]
    pub const fn initial(total: Option<u64>, unit: ProgressUnit) -> Self {
        Self {
            elapsed: Duration::ZERO,
            eta: None,
            rate_per_sec: None,
            current: 0,
            total,
            unit,
            fraction: None,
        }
    }

    /// 按指定 [`crate::Locale`] 格式化单行遥测摘要（7 语种强类型词典驱动）。
    #[must_use]
    pub fn summary_line(&self, locale: crate::Locale) -> String {
        let count_str = format_count(self.current, self.total, self.unit);
        let rate_str = format_rate_for_locale(self.rate_per_sec, self.unit, locale);
        let elapsed_str = format_duration_compact(self.elapsed);
        let eta_str = format_eta(self.eta);
        let cat =
            crate::i18n::catalogs::progress_telemetry::ProgressTelemetryCatalog::for_locale(locale);
        cat.fmt_summary_line(count_str, elapsed_str, eta_str, rate_str)
    }

    /// 格式化为简洁中文单行遥测摘要（例：`12/100 · 4.2 项/秒 · 已用 00:03 · 预计剩余 00:21`）。
    #[must_use]
    pub fn summary_line_zh(&self) -> String {
        self.summary_line(crate::Locale::ZhCn)
    }

    /// 格式化为简洁英文单行遥测摘要（例：`12/100 · 4.2/s · Elapsed 00:03 · ETA 00:21`）。
    #[must_use]
    pub fn summary_line_en(&self) -> String {
        self.summary_line(crate::Locale::EnUs)
    }
}

/// 将时长格式化为紧凑 `MM:SS` 或 `H:MM:SS`。
#[must_use]
pub fn format_duration_compact(duration: Duration) -> String {
    let total_secs = duration.as_secs();
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// 将 ETA 格式化为紧凑时长；不可估算时统一返回 `"—"`。
#[must_use]
pub fn format_eta(eta: Option<Duration>) -> String {
    match eta {
        Some(d) => format_duration_compact(d),
        None => ETA_UNAVAILABLE.to_owned(),
    }
}

/// 按指定 [`crate::Locale`] 将速率格式化为人类可读速率字符串；尚无有效速率时返回 `"—"`。
#[must_use]
pub fn format_rate_for_locale(
    rate_per_sec: Option<f64>,
    unit: ProgressUnit,
    locale: crate::Locale,
) -> String {
    let Some(r) = rate_per_sec.filter(|v| v.is_finite() && *v > 0.0001) else {
        return ETA_UNAVAILABLE.to_owned();
    };
    match unit {
        ProgressUnit::Items => {
            let suffix =
                crate::i18n::catalogs::progress_telemetry::ProgressTelemetryCatalog::for_locale(
                    locale,
                )
                .items_per_sec_suffix;
            if r >= 100.0 {
                format!("{r:.0} {suffix}")
            } else {
                format!("{r:.1} {suffix}")
            }
        }
        ProgressUnit::Bytes => format!("{}/s", format_bytes(r as u64)),
    }
}

/// 将速率格式化为人类可读速率字符串；尚无有效速率时返回 `"—"`。
#[must_use]
pub fn format_rate(rate_per_sec: Option<f64>, unit: ProgressUnit, prefer_zh: bool) -> String {
    let locale = if prefer_zh {
        crate::Locale::ZhCn
    } else {
        crate::Locale::EnUs
    };
    format_rate_for_locale(rate_per_sec, unit, locale)
}

/// 格式化 `current / total` 计数。
#[must_use]
pub fn format_count(current: u64, total: Option<u64>, unit: ProgressUnit) -> String {
    match (unit, total) {
        (ProgressUnit::Items, Some(t)) => format!("{current}/{t}"),
        (ProgressUnit::Items, None) => format!("{current}"),
        (ProgressUnit::Bytes, Some(t)) => format!("{}/{}", format_bytes(current), format_bytes(t)),
        (ProgressUnit::Bytes, None) => format_bytes(current),
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_snapshot_uses_explicit_dash_placeholder_for_eta_and_rate() {
        let snap = ProgressTelemetrySnapshot::initial(Some(100), ProgressUnit::Items);
        assert_eq!(format_duration_compact(snap.elapsed), "00:00");
        assert_eq!(format_eta(snap.eta), ETA_UNAVAILABLE);
        assert!(snap.summary_line_zh().contains("已用 00:00")); // lang-ok: localized zh UI copy
        assert!(snap.summary_line_zh().contains("预计剩余 —")); // lang-ok: localized zh UI copy
        assert!(snap.summary_line_en().contains("ETA —"));
    }

    #[test]
    fn telemetry_computes_smoothed_rate_and_eta_monotonically() {
        let t0 = Instant::now();
        let mut tel = ProgressTelemetry::start_at(t0, Some(100), ProgressUnit::Items);
        tel.update_at(t0 + Duration::from_secs(2), 20);
        let s1 = tel.snapshot_at(t0 + Duration::from_secs(2));
        assert_eq!(s1.current, 20);
        assert_eq!(s1.total, Some(100));
        assert!((s1.rate_per_sec.unwrap() - 10.0).abs() < 0.01);
        assert_eq!(s1.eta.unwrap().as_secs(), 8);
        assert!((s1.fraction.unwrap() - 0.2).abs() < 0.001);
    }

    #[test]
    fn indeterminate_total_keeps_eta_unavailable() {
        let t0 = Instant::now();
        let mut tel = ProgressTelemetry::start_at(t0, None, ProgressUnit::Bytes);
        tel.update_at(t0 + Duration::from_secs(1), 2 * 1024 * 1024);
        let snap = tel.snapshot_at(t0 + Duration::from_secs(1));
        assert!(snap.eta.is_none());
        assert_eq!(format_eta(snap.eta), ETA_UNAVAILABLE);
        assert!(snap.summary_line_zh().contains("2.0 MB/s"));
    }

    #[test]
    fn summary_line_and_rate_localize_across_all_seven_locales_without_raw_key_leak() {
        let t0 = Instant::now();
        let mut tel = ProgressTelemetry::start_at(t0, Some(100), ProgressUnit::Items);
        tel.update_at(t0 + Duration::from_secs(2), 20);
        let snap = tel.snapshot_at(t0 + Duration::from_secs(2));

        assert_eq!(crate::Locale::ALL.len(), 7);
        for locale in crate::Locale::ALL {
            let rate = format_rate_for_locale(snap.rate_per_sec, snap.unit, locale);
            let line = snap.summary_line(locale);
            assert!(!rate.is_empty(), "rate empty for {locale:?}");
            assert!(!line.is_empty(), "summary_line empty for {locale:?}");
            for raw_token in [
                "{count}",
                "{rate}",
                "{elapsed}",
                "{eta}",
                "summary_line",
                "items_per_sec_suffix",
            ] {
                assert!(
                    !line.contains(raw_token),
                    "raw key/placeholder `{raw_token}` leaked in {locale:?}: {line}"
                );
            }
            assert!(line.contains("20/100"));
            assert!(line.contains("00:02"));
            assert!(line.contains("00:08"));
        }

        assert_ne!(
            snap.summary_line(crate::Locale::ZhCn),
            snap.summary_line(crate::Locale::EnUs)
        );
        assert_ne!(
            snap.summary_line(crate::Locale::JaJp),
            snap.summary_line(crate::Locale::EnUs)
        );
        assert_eq!(
            format_rate(Some(10.0), ProgressUnit::Items, true),
            format_rate_for_locale(Some(10.0), ProgressUnit::Items, crate::Locale::ZhCn)
        );
        assert_eq!(
            format_rate(Some(10.0), ProgressUnit::Items, false),
            format_rate_for_locale(Some(10.0), ProgressUnit::Items, crate::Locale::EnUs)
        );
    }
}
