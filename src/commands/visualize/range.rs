use anyhow::{bail, Result};
use chrono::{DateTime, SecondsFormat, Utc};

use super::view::RangeInfo;

#[derive(Debug, Clone)]
pub struct TimeRange {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub label: String,
    /// `6h` when start is `now-6h` and end is `now`.
    pub relative_to_now: Option<String>,
}

const LADDER: [(u64, &str); 14] = [
    (1_000, "1s"),
    (5_000, "5s"),
    (10_000, "10s"),
    (30_000, "30s"),
    (60_000, "1m"),
    (300_000, "5m"),
    (600_000, "10m"),
    (900_000, "15m"),
    (1_800_000, "30m"),
    (3_600_000, "1h"),
    (10_800_000, "3h"),
    (21_600_000, "6h"),
    (43_200_000, "12h"),
    (86_400_000, "1d"),
];

pub fn resolve(start: &str, end: &str, now: DateTime<Utc>) -> Result<TimeRange> {
    let s = crate::time::parse_datetime_at(start, now)?;
    let e = crate::time::parse_datetime_at(end, now)?;
    if s >= e {
        bail!("--start must be before --end");
    }
    let relative_to_now = relative_part(start).filter(|_| end.trim().eq_ignore_ascii_case("now"));
    let label = match &relative_to_now {
        Some(r) => format!("last {r}"),
        None => "custom".into(),
    };
    Ok(TimeRange {
        start: s,
        end: e,
        label,
        relative_to_now,
    })
}

/// `now-6h` or `now - 6h` gives `6h`; any other form gives None.
fn relative_part(start: &str) -> Option<String> {
    let rest = start.trim().strip_prefix("now")?.trim().strip_prefix('-')?;
    let rest = rest.trim();
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let unit = &rest[digits..];
    (digits > 0 && !unit.is_empty() && unit.chars().all(|c| c.is_ascii_alphabetic()))
        .then(|| rest.to_string())
}

pub fn header_span(r: &TimeRange) -> String {
    let (s, e) = if r.start.date_naive() == r.end.date_naive() {
        (r.start.format("%H:%M"), r.end.format("%H:%M"))
    } else {
        (r.start.format("%b %-d %H:%M"), r.end.format("%b %-d %H:%M"))
    };
    format!("{s} → {e} UTC ({})", r.label)
}

pub fn bucket(r: &TimeRange) -> (u64, String) {
    let span_ms = (r.end - r.start).num_milliseconds().max(0) as u64;
    let want = span_ms.div_ceil(60);
    let (ms, name) = LADDER
        .iter()
        .find(|(ms, _)| *ms >= want)
        .unwrap_or(&LADDER[LADDER.len() - 1]);
    (*ms, (*name).to_string())
}

/// A `--step` such as `1h` or `30s`, or plain seconds such as `60`, as milliseconds and its text.
pub fn step(text: &str) -> Result<(u64, String)> {
    let ms = match text.trim().parse::<f64>() {
        Ok(secs) => (secs * 1000.0) as u64,
        Err(_) => humantime::parse_duration(text.trim())
            .map_err(|e| {
                anyhow::anyhow!("Could not parse step '{text}': {e}. Examples: '30s', '5m', '1h'.")
            })?
            .as_millis() as u64,
    };
    if ms == 0 {
        bail!("Step '{text}' must be more than 0.");
    }
    Ok((ms, text.trim().to_string()))
}

pub fn api_time(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Epoch-aligned buckets of `step_ms` that cover the range.
pub struct Grid {
    pub first: i64,
    pub step: i64,
    pub count: usize,
}

impl Grid {
    pub fn new(r: &TimeRange, step_ms: u64) -> Grid {
        let step = step_ms as i64;
        let first = r.start.timestamp_millis().div_euclid(step) * step;
        let count = ((r.end.timestamp_millis() - first) as u64)
            .div_ceil(step_ms)
            .max(1) as usize;
        Grid { first, step, count }
    }

    /// The bucket of `t`; a time outside the range goes to the first or last bucket.
    pub fn index(&self, t: DateTime<Utc>) -> usize {
        (t.timestamp_millis() - self.first)
            .div_euclid(self.step)
            .clamp(0, self.count as i64 - 1) as usize
    }

    pub fn times(&self) -> Vec<DateTime<Utc>> {
        (0..self.count as i64)
            .filter_map(|i| DateTime::from_timestamp_millis(self.first + i * self.step))
            .collect()
    }
}

pub fn to_info(r: &TimeRange) -> RangeInfo {
    RangeInfo {
        start: r.start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        end: r.end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        label: r.label.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 16, 10, 41, 0).unwrap()
    }

    #[test]
    fn last_hour_label_and_header() {
        let r = resolve("now-1h", "now", now()).unwrap();
        assert_eq!(r.label, "last 1h");
        assert_eq!(r.relative_to_now.as_deref(), Some("1h"));
        assert_eq!(header_span(&r), "09:41 → 10:41 UTC (last 1h)");
    }

    #[test]
    fn multi_day_header_has_dates() {
        let r = resolve("now-7d", "now", now()).unwrap();
        assert_eq!(header_span(&r), "Dec 9 10:41 → Dec 16 10:41 UTC (last 7d)");
    }

    #[test]
    fn custom_range_label() {
        let r = resolve("2026-12-16T00:00:00Z", "now", now()).unwrap();
        assert_eq!(r.label, "custom");
        assert_eq!(r.relative_to_now, None);
        let r = resolve("now - 3h", "now", now()).unwrap();
        assert_eq!(r.label, "last 3h");
        let r = resolve("now-3h", "now-1h", now()).unwrap();
        assert_eq!(r.label, "custom");
    }

    #[test]
    fn step_takes_a_duration_or_seconds() {
        assert_eq!(step("1h").unwrap(), (3_600_000, "1h".into()));
        assert_eq!(step("60").unwrap().0, 60_000);
        assert!(step("0").is_err());
        assert!(step("soon").is_err());
    }

    #[test]
    fn bucket_for_1h_is_1m() {
        let r = resolve("now-1h", "now", now()).unwrap();
        assert_eq!(bucket(&r), (60_000, "1m".into()));
    }

    #[test]
    fn bucket_for_6h_is_10m() {
        let r = resolve("now-6h", "now", now()).unwrap();
        assert_eq!(bucket(&r), (600_000, "10m".into()));
    }

    #[test]
    fn bucket_for_7d_is_3h() {
        let r = resolve("now-7d", "now", now()).unwrap();
        assert_eq!(bucket(&r), (10_800_000, "3h".into()));
    }

    #[test]
    fn bucket_caps_at_1d() {
        let r = resolve("now-365d", "now", now()).unwrap();
        assert_eq!(bucket(&r).1, "1d");
    }

    #[test]
    fn start_after_end_is_an_error() {
        let err = resolve("now", "now-1h", now()).unwrap_err();
        assert_eq!(err.to_string(), "--start must be before --end");
    }

    #[test]
    fn grid_aligns_and_clamps() {
        let r = resolve("2026-12-16T09:05:00Z", "2026-12-16T10:00:00Z", now()).unwrap();
        let g = Grid::new(&r, 600_000);
        assert_eq!(g.count, 6);
        assert_eq!(g.times()[0].to_rfc3339(), "2026-12-16T09:00:00+00:00");
        assert_eq!(g.index(r.start), 0);
        assert_eq!(g.index(r.end + chrono::Duration::hours(1)), 5);
        assert_eq!(api_time(r.start), "2026-12-16T09:05:00.000Z");
    }

    #[test]
    fn info_is_rfc3339() {
        let i = to_info(&resolve("now-1h", "now", now()).unwrap());
        assert_eq!(i.start, "2026-12-16T09:41:00Z");
        assert_eq!(i.label, "last 1h");
    }
}
