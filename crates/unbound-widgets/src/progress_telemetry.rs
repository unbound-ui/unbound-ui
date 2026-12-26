use std::time::{Duration, Instant};

pub const ETA_UNAVAILABLE: &str = "—";

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressUnit {
    #[default]
    Items,
    Bytes,
}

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
    #[must_use]
    pub fn start(total: Option<u64>, unit: ProgressUnit) -> Self {
        Self::start_at(Instant::now(), total, unit)
    }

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

    pub fn set_total(&mut self, total: Option<u64>) {
        self.total = total;
    }

    pub fn update(&mut self, current: u64) {
        self.update_at(Instant::now(), current);
    }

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

    #[must_use]
    pub fn snapshot(&self) -> ProgressTelemetrySnapshot {
        self.snapshot_at(Instant::now())
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct ProgressTelemetrySnapshot {
    pub elapsed: Duration,
    pub eta: Option<Duration>,
    pub rate_per_sec: Option<f64>,
    pub current: u64,
    pub total: Option<u64>,
    pub unit: ProgressUnit,
    pub fraction: Option<f32>,
}

impl ProgressTelemetrySnapshot {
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

    #[must_use]
    pub fn summary_line_zh(&self) -> String {
        self.summary_line(crate::Locale::ZhCn)
    }

    #[must_use]
    pub fn summary_line_en(&self) -> String {
        self.summary_line(crate::Locale::EnUs)
    }
}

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

#[must_use]
pub fn format_eta(eta: Option<Duration>) -> String {
    match eta {
        Some(d) => format_duration_compact(d),
        None => ETA_UNAVAILABLE.to_owned(),
    }
}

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

#[must_use]
pub fn format_rate(rate_per_sec: Option<f64>, unit: ProgressUnit, prefer_zh: bool) -> String {
    let locale = if prefer_zh {
        crate::Locale::ZhCn
    } else {
        crate::Locale::EnUs
    };
    format_rate_for_locale(rate_per_sec, unit, locale)
}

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
