//! `cx metrics count-label-values`: one small query per label, one at a time.

use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use colored::Colorize;
use serde_json::{json, Value};

use super::api::MetricsApi;
use super::promql;
use crate::config::OutputFormat;
use crate::error::CxError;
use crate::execution::{report_errors_and_collect_successes, ExecutionTarget};
use crate::render;

const MAX_WINDOW_SECS: u64 = 3600;

/// Clap parser for `--window`, in seconds.
pub fn parse_window(input: &str) -> Result<u64, String> {
    let window = humantime::parse_duration(input.trim())
        .map_err(|e| format!("{e}. Examples: '5m', '15m', '1h'"))?;
    if window.subsec_nanos() != 0 || !(1..=MAX_WINDOW_SECS).contains(&window.as_secs()) {
        return Err("must be between 1 second and 1 hour, in whole seconds".to_string());
    }
    Ok(window.as_secs())
}

struct Counts {
    /// `None` for the labels that were not counted because a query failed.
    labels: Vec<(String, Option<u64>)>,
    error: Option<anyhow::Error>,
}

async fn count_label(
    api: &MetricsApi<'_>,
    matchers: &str,
    label: &str,
    window_secs: u64,
    at: &str,
) -> Result<u64> {
    let query = promql::count_values_query(matchers, label, window_secs);
    let resp = api.query(&query, Some(at)).await?;
    if resp.status != "success" {
        bail!("Query returned non-success status: {}", resp.status);
    }
    // No sample means that no series has this label in the window.
    let Some(sample) = resp.data.result.first() else {
        return Ok(0);
    };
    sample.value[1]
        .as_str()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| anyhow!("Unexpected count: {}", sample.value[1]))
}

/// Counts label by label and stops at the first failure.
async fn count_labels(
    target: &ExecutionTarget,
    matchers: &str,
    window_secs: u64,
    now: DateTime<Utc>,
) -> Result<Counts> {
    let api = MetricsApi::new(&target.client);
    let time = |t: DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Millis, true);
    let at = time(now);
    let start = time(now - Duration::seconds(window_secs as i64));
    let resp = api
        .labels_in_range(&format!("{{{matchers}}}"), &start, &at)
        .await?;
    if resp.status != "success" {
        bail!("Request returned non-success status: {}", resp.status);
    }

    let mut labels = Vec::new();
    let mut error = None;
    for label in resp.data.into_iter().filter(|l| l != "__name__") {
        let count = match error {
            Some(_) => None,
            None => count_label(&api, matchers, &label, window_secs, &at)
                .await
                .map_err(|e| error = Some(e))
                .ok(),
        };
        labels.push((label, count));
    }
    match error {
        Some(e) if labels.iter().all(|(_, count)| count.is_none()) => Err(e),
        error => Ok(Counts { labels, error }),
    }
}

/// A bad key fails only its own profile. Any other failure can mean an
/// overloaded backend, so it also stops the profiles that come after it.
fn is_credentials_error(e: &anyhow::Error) -> bool {
    matches!(
        e.downcast_ref(),
        Some(CxError::Auth(_) | CxError::Permission(_))
    )
}

pub async fn run_count_label_values(
    targets: &[Arc<ExecutionTarget>],
    metric: &str,
    selector: Option<&str>,
    window_secs: u64,
    output: OutputFormat,
) -> Result<()> {
    let matchers = promql::matchers(metric, selector)?;
    eprintln!(
        "{}",
        "Counting label values, one label at a time...".dimmed()
    );

    // Not `fan_out`: at most one request is in flight, also across profiles.
    let now = Utc::now();
    let mut per_profile = Vec::new();
    let mut stopped = false;
    for target in targets {
        let result = if stopped {
            Err(anyhow!("not queried, because an earlier profile failed"))
        } else {
            count_labels(target, &matchers, window_secs, now).await
        };
        let failure = match &result {
            Ok(counts) => counts.error.as_ref(),
            Err(e) => Some(e),
        };
        stopped |= failure.is_some_and(|e| !is_credentials_error(e));
        per_profile.push((target.profile_name.clone(), result));
    }

    let include_profile = targets.len() > 1;
    let mut rows = Vec::new();
    let mut partial = Vec::new();
    for (profile, counts) in report_errors_and_collect_successes(per_profile)? {
        if let Some(e) = counts.error {
            let done = counts.labels.iter().filter(|(_, c)| c.is_some()).count();
            partial.push(format!(
                "Partial result for profile '{profile}': counted {done} of {} labels, then \
                 stopped at '{}': {e:#}",
                counts.labels.len(),
                counts.labels[done].0,
            ));
        }
        for (label, count) in counts.labels {
            rows.push((profile.clone(), label, count));
        }
    }
    render_counts(rows, include_profile, output)?;
    if !partial.is_empty() {
        bail!(partial.join("\n"));
    }
    if stopped {
        bail!("Partial result: a profile failed, so not every profile was counted.");
    }
    Ok(())
}

fn render_counts(
    rows: Vec<(String, String, Option<u64>)>,
    include_profile: bool,
    output: OutputFormat,
) -> Result<()> {
    if output == OutputFormat::Text {
        if rows.is_empty() {
            render::print_no_results("No labels found. Check the metric name and --selector.");
            return Ok(());
        }
        let rows = rows
            .into_iter()
            .map(|(profile, label, count)| {
                let count = count.map_or("not counted".to_string(), |c| c.to_string());
                vec![profile, label, count]
            })
            .collect();
        render::render_table(&["Label", "Distinct values"], rows, include_profile);
        return Ok(());
    }
    let rows: Vec<Value> = rows
        .into_iter()
        .map(|(profile, label, count)| {
            let mut row = json!({"label": label, "distinct_values": count});
            if include_profile {
                row["profile"] = json!(profile);
            }
            row
        })
        .collect();
    match output {
        OutputFormat::Toon => render::render_toon(&rows),
        _ => render::render_json(&rows),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_is_capped_at_one_hour() {
        assert_eq!(parse_window("5m"), Ok(300));
        assert_eq!(parse_window("1h"), Ok(3600));
        for bad in ["0s", "500ms", "61m", "1d", "5", ""] {
            assert!(parse_window(bad).is_err(), "{bad}");
        }
    }
}
