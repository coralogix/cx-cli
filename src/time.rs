use anyhow::{bail, Result};
use chrono::{DateTime, SecondsFormat, Utc};

/// Parse a time expression into the exact UTC timestamp format expected by the
/// Dataprime API (`2006-01-02T15:04:05.000Z`).
///
/// Accepted forms:
/// - `now`               → current UTC time
/// - `now-1h`            → relative: subtract a duration
/// - `now - 3d`          → spaces around the minus are fine
/// - ISO-8601            → `2024-01-01T00:00:00Z` or any RFC3339 variant
///
/// Duration tokens are powered by [`humantime`] and support `s`, `m`, `h`,
/// `d`, `w` and compound forms like `1h30m`.
pub fn parse_timestamp(input: &str) -> Result<String> {
    Ok(format_api_timestamp(parse_datetime(input)?))
}

/// Parse a time that may lie in the future: `now+1h` (spaces around the plus
/// are fine) or anything [`parse_timestamp`] accepts. For commands that
/// schedule something; query commands keep rejecting `now+...`.
pub fn parse_timestamp_allowing_future(input: &str) -> Result<String> {
    let Some(duration_str) = input
        .trim()
        .strip_prefix("now")
        .and_then(|rest| rest.trim().strip_prefix('+'))
    else {
        return parse_timestamp(input);
    };
    let std_duration = humantime::parse_duration(duration_str.trim()).map_err(|e| {
        anyhow::anyhow!(
            "Could not parse duration '{}' in '{input}': {e}. \
             Examples: 'now+1h', 'now+30m', 'now+3d'.",
            duration_str.trim()
        )
    })?;
    let instant = chrono::Duration::from_std(std_duration)
        .ok()
        .and_then(|duration| Utc::now().checked_add_signed(duration))
        .ok_or_else(|| anyhow::anyhow!("'{input}' is too far in the future."))?;
    Ok(format_api_timestamp(instant))
}

/// Parse the same time expressions as [`parse_timestamp`], returning an RFC 3339
/// instant at nanosecond precision.
pub fn parse_timestamp_nanos(input: &str) -> Result<String> {
    parse_timestamp_nanos_at(input, Utc::now())
}

/// [`parse_timestamp_nanos`] with `now` as the current time, so several bounds can share one
/// clock reading.
pub fn parse_timestamp_nanos_at(input: &str, now: DateTime<Utc>) -> Result<String> {
    Ok(parse_datetime_at(input, now)?.to_rfc3339_opts(SecondsFormat::Nanos, true))
}

/// Parse the same time expressions as [`parse_timestamp`], returning an RFC 3339
/// instant at microsecond precision. For APIs (like Olly artifacts) whose
/// timestamps carry microseconds, so a returned timestamp can be sent back as
/// an inclusive bound.
pub fn parse_timestamp_micros(input: &str) -> Result<String> {
    Ok(parse_datetime(input)?.to_rfc3339_opts(SecondsFormat::Micros, true))
}

/// Parse the same time expressions as [`parse_timestamp`], returning a Unix
/// epoch in seconds. For APIs (like service-catalog v2) that take an
/// `int64` seconds timestamp rather than an RFC3339 string.
pub fn parse_timestamp_epoch_seconds(input: &str) -> Result<i64> {
    Ok(parse_datetime(input)?.timestamp())
}

/// Parse the same time expressions as [`parse_timestamp`], cut down to the
/// whole minute (`2024-01-01T12:34:00Z`). For APIs (like SLO status) that
/// reject seconds.
pub fn parse_timestamp_whole_minute(input: &str) -> Result<String> {
    Ok(format_whole_minute(parse_datetime(input)?))
}

/// The instant one duration (`4h`, `7d`, `1h30m`) before now, cut down to the
/// whole minute like [`parse_timestamp_whole_minute`].
pub fn whole_minute_before_now(duration: &str) -> Result<String> {
    let std_duration = humantime::parse_duration(duration.trim()).map_err(|error| {
        anyhow::anyhow!(
            "Could not parse duration '{duration}': {error}. \
             Examples: '1h', '30m', '3d', '1w'."
        )
    })?;
    Ok(format_whole_minute(
        before(Utc::now(), std_duration)
            .ok_or_else(|| anyhow::anyhow!("'{duration}' is too far in the past."))?,
    ))
}

/// `None` when the duration is longer than the calendar reaches back.
fn before(instant: DateTime<Utc>, duration: std::time::Duration) -> Option<DateTime<Utc>> {
    instant.checked_sub_signed(chrono::Duration::from_std(duration).ok()?)
}

fn format_whole_minute(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:00Z").to_string()
}

fn parse_datetime(input: &str) -> Result<DateTime<Utc>> {
    parse_datetime_at(input, Utc::now())
}

pub fn parse_datetime_at(input: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>> {
    let trimmed = input.trim();

    let dt: DateTime<Utc> = if trimmed.eq_ignore_ascii_case("now") {
        now
    } else if let Some(rest) = trimmed.strip_prefix("now") {
        let rest = rest.trim();
        if let Some(duration_str) = rest.strip_prefix('-') {
            let duration_str = duration_str.trim();
            let std_duration = humantime::parse_duration(duration_str).map_err(|e| {
                anyhow::anyhow!(
                    "Could not parse duration '{}' in '{}': {e}. \
                     Examples: '1h', '30m', '3d', '1w'.",
                    duration_str,
                    input
                )
            })?;
            before(now, std_duration)
                .ok_or_else(|| anyhow::anyhow!("'{input}' is too far in the past."))?
        } else {
            bail!(
                "Invalid time expression '{}'. \
                 Use 'now', 'now-1h', 'now - 3d', or an ISO-8601 timestamp.",
                input
            );
        }
    } else {
        trimmed.parse::<DateTime<Utc>>().map_err(|_| {
            anyhow::anyhow!(
                "Could not parse time '{}'. \
                 Use 'now', 'now-1h', 'now - 3d', or ISO-8601 (e.g. '2024-01-01T00:00:00Z').",
                input
            )
        })?
    };

    Ok(dt)
}

/// Format a UTC instant as the API's exact timestamp string.
/// Example output: `2024-01-01T12:00:00.000Z`
fn format_api_timestamp(dt: DateTime<Utc>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nanos_keeps_every_sub_second_digit() {
        assert_eq!(
            parse_timestamp_nanos("2026-09-03T13:26:58.137128537Z").unwrap(),
            "2026-09-03T13:26:58.137128537Z"
        );
    }

    /// Nine digits always, so the string is one shape whatever the input.
    #[test]
    fn nanos_pads_a_whole_second() {
        assert_eq!(
            parse_timestamp_nanos("2026-09-06T00:00:00Z").unwrap(),
            "2026-09-06T00:00:00.000000000Z"
        );
    }

    #[test]
    fn nanos_normalizes_an_offset_to_utc() {
        assert_eq!(
            parse_timestamp_nanos("2026-09-06T02:00:00+02:00").unwrap(),
            "2026-09-06T00:00:00.000000000Z"
        );
    }

    #[test]
    fn nanos_accepts_the_relative_forms_too() {
        let ts = parse_timestamp_nanos("now-7d").unwrap();
        assert!(ts.ends_with('Z'), "got: {ts}");
        chrono::DateTime::parse_from_rfc3339(&ts).expect("must stay RFC 3339");
    }

    /// The millisecond formatter keeps its behaviour: five other commands read
    /// windows with it and none of them want nine digits.
    #[test]
    fn the_millisecond_formatter_is_unchanged() {
        assert_eq!(
            parse_timestamp("2026-09-03T13:26:58.137128537Z").unwrap(),
            "2026-09-03T13:26:58.137Z"
        );
    }

    #[test]
    fn now_produces_a_timestamp() {
        let ts = parse_timestamp("now").unwrap();
        assert!(ts.ends_with('Z'));
        assert!(ts.contains('T'));
    }

    #[test]
    fn now_with_spaces_works() {
        let ts = parse_timestamp("  now  ").unwrap();
        assert!(ts.ends_with('Z'));
    }

    #[test]
    fn relative_compact() {
        let ts = parse_timestamp("now-1h").unwrap();
        assert!(ts.ends_with('Z'));
    }

    #[test]
    fn relative_with_spaces() {
        let ts = parse_timestamp("now - 3d").unwrap();
        assert!(ts.ends_with('Z'));
    }

    #[test]
    fn iso8601_passthrough() {
        let ts = parse_timestamp("2024-01-01T00:00:00Z").unwrap();
        assert_eq!(ts, "2024-01-01T00:00:00.000Z");
    }

    #[test]
    fn invalid_expression_errors() {
        assert!(parse_timestamp("yesterday").is_err());
        assert!(parse_timestamp("now+1h").is_err());
        assert!(parse_timestamp("now-300000y").is_err());
        assert!(whole_minute_before_now("300000y").is_err());
    }

    #[test]
    fn allowing_future_adds_the_duration_and_keeps_other_forms() {
        let parsed = |input| {
            parse_timestamp_allowing_future(input)
                .unwrap()
                .parse::<DateTime<Utc>>()
                .unwrap()
        };
        for input in ["now+1h", "now + 1h", " now +1h "] {
            let ahead = (parsed(input) - Utc::now()).num_seconds();
            assert!((3595..=3600).contains(&ahead), "{input}: {ahead}");
        }
        assert!((parsed("now-1h") - Utc::now()).num_seconds() < -3590);
        assert_eq!(
            parse_timestamp_allowing_future("2026-12-01T09:00:00+02:00").unwrap(),
            "2026-12-01T07:00:00.000Z"
        );
        assert!(parse_timestamp_allowing_future("now+soon").is_err());
        assert!(parse_timestamp_allowing_future("now+300000y").is_err());
        assert!(parse_timestamp_allowing_future("tomorrow").is_err());
    }

    #[test]
    fn whole_minute_drops_seconds() {
        assert_eq!(
            parse_timestamp_whole_minute("2026-11-01T10:15:42.137Z").unwrap(),
            "2026-11-01T10:15:00Z"
        );
    }

    #[test]
    fn whole_minute_accepts_the_relative_forms_too() {
        let ts = parse_timestamp_whole_minute("now-4h").unwrap();
        assert!(ts.ends_with(":00Z"), "got: {ts}");
        assert_eq!(ts.len(), 20);
    }

    // ── parse_timestamp_epoch_seconds ────────────────────────────────────────

    #[test]
    fn epoch_seconds_iso8601_is_exact() {
        assert_eq!(
            parse_timestamp_epoch_seconds("2024-01-01T00:00:00Z").unwrap(),
            1_704_067_200
        );
    }

    #[test]
    fn epoch_seconds_relative_is_in_the_past() {
        let now = Utc::now().timestamp();
        let one_hour_ago = parse_timestamp_epoch_seconds("now-1h").unwrap();
        assert!(one_hour_ago < now);
        assert!(now - one_hour_ago >= 3600 - 2, "should be ~1h in the past");
    }

    #[test]
    fn epoch_seconds_invalid_expression_errors() {
        assert!(parse_timestamp_epoch_seconds("yesterday").is_err());
    }
}
