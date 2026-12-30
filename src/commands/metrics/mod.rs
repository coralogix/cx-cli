use std::sync::Arc;

use anyhow::{bail, Result};
use chrono::{DateTime, SecondsFormat, Utc};
use colored::Colorize;
use serde_json::{json, Value};
use toon_format::encode_default as toon_encode;

pub mod api;

use api::{
    MetricRangeSeries, MetricsApi, PromQueryInstantResponse, PromQueryInstantResult,
    PromQueryRangeResponse,
};

use crate::api_client::CxClient;
use crate::commands::dataprime::semantic_search::{semantic_metric_lookup, SemanticMetricResult};
use crate::config::OutputFormat;
use crate::execution::{fan_out, report_errors_and_collect_successes, ExecutionTarget};
use crate::render;
use crate::time::parse_timestamp;

// ── Join guard ────────────────────────────────────────────────────────────────

/// The most `or` joins a query can have before cx refuses to send it.
const MAX_JOINS: usize = 10;

/// Counts the `or` operators of `expr`. Skips strings, `#` comments and the
/// `{...}` label filters, where an `or` is one read and not a sub-query.
fn count_joins(expr: &str) -> usize {
    let mut code = String::new();
    let mut in_braces = false;
    let mut chars = expr.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' | '`' => {
                while let Some(d) = chars.next() {
                    if d == c {
                        break;
                    }
                    if d == '\\' && c != '`' {
                        chars.next();
                    }
                }
                code.push(' ');
            }
            '#' => {
                chars.by_ref().find(|&d| d == '\n');
                code.push(' ');
            }
            '{' | '}' => {
                in_braces = c == '{';
                code.push(' ');
            }
            _ if in_braces => {}
            c => code.push(c),
        }
    }
    code.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':' | '.')))
        .filter(|w| w.eq_ignore_ascii_case("or"))
        .count()
}

/// Refuses a query that joins many sub-queries with `or`: they all run at
/// the same time, so the query is very heavy. The agent error does not
/// mention `--yes`, so an agent does not take it as permission.
pub fn refuse_many_joins(expr: &str, yes: bool, agent_mode: bool) -> Result<()> {
    let joins = count_joins(expr);
    if yes || joins <= MAX_JOINS {
        return Ok(());
    }
    let skip = if agent_mode {
        ""
    } else {
        "\nPass --yes to send it anyway."
    };
    bail!(
        "This query joins {} sub-queries with `or`. They all run at the same time, so the \
         query is very heavy and can time out or be rejected. The query was not sent.\n\
         Run one query per label (or per metric), one after another. If one of them times out \
         or gets a 429 or 5xx error, stop and do not send the rest. \
         To count the distinct values of one label, run: \
         cx metrics query 'count(count by (<label>) (<metric>{{<label>!=\"\"}}))'{skip}",
        joins + 1
    );
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn format_labels(metric: &std::collections::HashMap<String, String>) -> String {
    let pairs = metric
        .iter()
        .map(|(k, v)| format!("{k}=\"{v}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{{pairs}}}")
}

/// Wildcard pattern matching for metric name search.
/// `*` matches any sequence of characters (including empty).
/// Case-sensitive.
fn matches_pattern(name: &str, pattern: &str) -> bool {
    if !pattern.contains('*') {
        return name.contains(pattern);
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !name.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if i == parts.len() - 1 {
            return name[pos..].ends_with(part);
        } else {
            match name[pos..].find(part) {
                Some(idx) => pos += idx + part.len(),
                None => return false,
            }
        }
    }
    true
}

/// Build toon-ready flat JSON rows from instant samples.  Includes the profile
/// name as an extra column only when `include_profile` is true.
pub(crate) fn instant_samples_to_toon_rows(samples: &[Value], include_profile: bool) -> Vec<Value> {
    // Collect sorted metric label keys first, optionally append "profile", then "value".
    // Keeping "value" at the end mirrors the original ordering and is friendlier
    // to toon-format's tabular layout heuristic.
    let all_keys: Vec<String> = {
        let mut set = std::collections::BTreeSet::new();
        for s in samples {
            if let Some(metric) = s.get("metric").and_then(|m| m.as_object()) {
                for k in metric.keys() {
                    set.insert(k.clone());
                }
            }
        }
        let mut keys: Vec<String> = set.into_iter().collect();
        if include_profile {
            keys.push("profile".to_string());
        }
        keys.push("value".to_string());
        keys
    };

    samples
        .iter()
        .map(|s| {
            let mut obj = serde_json::Map::new();
            for k in &all_keys {
                let v = match k.as_str() {
                    "value" => s
                        .get("value")
                        .and_then(|arr| arr.get(1))
                        .cloned()
                        .unwrap_or(Value::Null),
                    "profile" => s.get("profile").cloned().unwrap_or(Value::Null),
                    _ => s
                        .get("metric")
                        .and_then(|m| m.get(k))
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new())),
                };
                obj.insert(k.clone(), v);
            }
            Value::Object(obj)
        })
        .collect()
}

fn epoch_to_iso(v: &Value) -> String {
    let f = match v.as_f64() {
        Some(f) => f,
        None => return v.to_string(),
    };
    let secs = f as i64;
    let nanos = (f.fract() * 1_000_000_000.0) as u32;
    DateTime::<Utc>::from_timestamp(secs, nanos)
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_else(|| v.to_string())
}

/// Like `epoch_to_iso`, but keeps the milliseconds of a scraped sample.
fn epoch_to_iso_millis(v: &Value) -> String {
    v.as_f64()
        .and_then(|f| DateTime::<Utc>::from_timestamp_millis((f * 1000.0).round() as i64))
        .map(|dt| dt.to_rfc3339_opts(SecondsFormat::AutoSi, true))
        .unwrap_or_else(|| v.to_string())
}

/// Build toon-ready pivoted JSON rows from range samples.
/// Each series becomes one row; ISO timestamps are used as column headers so
/// label values are not repeated across data points.
pub(crate) fn range_samples_to_toon_rows(samples: &[Value], include_profile: bool) -> Vec<Value> {
    // Collect all unique ISO timestamps across all series (BTreeSet sorts them chronologically).
    let all_timestamps: Vec<String> = {
        let mut set = std::collections::BTreeSet::new();
        for s in samples {
            if let Some(arr) = s.get("values").and_then(|v| v.as_array()) {
                for point in arr {
                    if let Some(epoch) = point.get(0) {
                        set.insert(epoch_to_iso(epoch));
                    }
                }
            }
        }
        set.into_iter().collect()
    };

    // Collect all unique metric label keys (sorted).
    let label_keys: Vec<String> = {
        let mut set = std::collections::BTreeSet::new();
        for s in samples {
            if let Some(metric) = s.get("metric").and_then(|m| m.as_object()) {
                for k in metric.keys() {
                    set.insert(k.clone());
                }
            }
        }
        set.into_iter().collect()
    };

    // Column order: sorted label keys → optional profile → sorted timestamps.
    let mut all_columns: Vec<String> = label_keys;
    if include_profile {
        all_columns.push("profile".to_string());
    }
    all_columns.extend(all_timestamps.iter().cloned());

    let ts_set: std::collections::HashSet<String> = all_timestamps.into_iter().collect();

    samples
        .iter()
        .map(|s| {
            // Build a per-series lookup: ISO timestamp → value.
            let ts_to_val: std::collections::HashMap<String, Value> = s
                .get("values")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|point| {
                            let val = point.get(1)?.clone();
                            Some((epoch_to_iso(point.get(0)?), val))
                        })
                        .collect()
                })
                .unwrap_or_default();

            let mut obj = serde_json::Map::new();
            for col in &all_columns {
                let v = if ts_set.contains(col) {
                    ts_to_val
                        .get(col)
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new()))
                } else if col == "profile" {
                    s.get("profile").cloned().unwrap_or(Value::Null)
                } else {
                    s.get("metric")
                        .and_then(|m| m.get(col))
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::new()))
                };
                obj.insert(col.clone(), v);
            }
            Value::Object(obj)
        })
        .collect()
}

/// Build toon-ready flat JSON rows from the raw samples of a range vector: one
/// row per sample, with "timestamp" and "value" as the last columns.
/// Not pivoted like `range_samples_to_toon_rows`: raw samples have no common
/// step, so each series could add its own timestamp columns.
fn raw_samples_to_toon_rows(series: &[Value], include_profile: bool) -> Vec<Value> {
    // Pick one label mapping for the whole table, including sparse labels.
    let labels: std::collections::BTreeSet<_> = series
        .iter()
        .filter_map(|s| s["metric"].as_object())
        .flat_map(|metric| metric.keys())
        .collect();
    let columns: Vec<_> = labels
        .iter()
        .map(|&key| {
            let mut column = key.clone();
            if matches!(key.as_str(), "timestamp" | "value")
                || (include_profile && key == "profile")
            {
                while labels.contains(&column) {
                    column = format!("label_{column}");
                }
            }
            (key, column)
        })
        .collect();

    let mut rows = Vec::new();
    for s in series {
        let Some(points) = s["values"].as_array() else {
            continue;
        };
        let mut row = serde_json::Map::new();
        for (key, column) in &columns {
            let label = s["metric"].get(*key).cloned().unwrap_or_else(|| json!(""));
            row.insert(column.clone(), label);
        }
        if include_profile {
            row.insert("profile".into(), s["profile"].clone());
        }
        for point in points {
            row.insert(
                "timestamp".into(),
                Value::String(epoch_to_iso_millis(&point[0])),
            );
            row.insert("value".into(), point[1].clone());
            rows.push(Value::Object(row.clone()));
        }
    }
    rows
}

// ── Normalise metric responses to optionally tagged JSON rows ─────────────────

/// Convert a `PromQueryInstantResponse` into flat JSON rows.
fn instant_response_to_rows(
    profile: &str,
    resp: PromQueryInstantResponse,
    include_profile: bool,
) -> Vec<Value> {
    let samples = match resp.data.result {
        PromQueryInstantResult::Vector(samples) => samples,
        PromQueryInstantResult::Matrix(series) => {
            return range_series_to_rows(profile, series, include_profile)
        }
    };
    samples
        .into_iter()
        .map(|s| {
            if include_profile {
                json!({
                    "profile": profile,
                    "metric": s.metric,
                    "value": s.value,
                })
            } else {
                json!({
                    "metric": s.metric,
                    "value": s.value,
                })
            }
        })
        .collect()
}

/// Convert the series of a matrix result into flat JSON rows.
fn range_series_to_rows(
    profile: &str,
    series: Vec<MetricRangeSeries>,
    include_profile: bool,
) -> Vec<Value> {
    series
        .into_iter()
        .map(|s| {
            if include_profile {
                json!({
                    "profile": profile,
                    "metric": s.metric,
                    "values": s.values,
                })
            } else {
                json!({
                    "metric": s.metric,
                    "values": s.values,
                })
            }
        })
        .collect()
}

// ── Text rendering helpers ───────────────────────────────────────────────────

fn extract_labels(sample: &Value) -> String {
    sample
        .get("metric")
        .and_then(|m| m.as_object())
        .map(|m| {
            let map: std::collections::HashMap<String, String> = m
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect();
            format_labels(&map)
        })
        .unwrap_or_default()
}

fn extract_instant_value(sample: &Value) -> String {
    sample
        .get("value")
        .and_then(|arr| arr.get(1))
        .and_then(|v| v.as_str())
        .unwrap_or("-")
        .to_string()
}

fn extract_profile(sample: &Value) -> String {
    sample
        .get("profile")
        .and_then(|v| v.as_str())
        .unwrap_or("-")
        .to_string()
}

/// Print the series of a matrix result as a table with one row per point.
fn render_series_table(series: &[Value], include_profile: bool) {
    let mut rows: Vec<Vec<String>> = Vec::new();
    for s in series {
        let profile = extract_profile(s);
        let labels = extract_labels(s);
        if let Some(values) = s.get("values").and_then(|v| v.as_array()) {
            for point in values {
                let ts = point.get(0).map(|v| v.to_string()).unwrap_or_default();
                let val = point
                    .get(1)
                    .and_then(|v| v.as_str())
                    .unwrap_or("-")
                    .to_string();
                rows.push(vec![profile.clone(), labels.clone(), ts, val]);
            }
        }
    }
    render::render_table(&["Labels", "Timestamp", "Value"], rows, include_profile);
}

// ── Execute helpers ───────────────────────────────────────────────────────────

async fn execute_instant(
    target: Arc<ExecutionTarget>,
    expr: String,
    time_ts: Option<String>,
) -> Result<PromQueryInstantResponse> {
    let api = MetricsApi::new(&target.client);
    let resp = api.query(&expr, time_ts.as_deref()).await?;
    if resp.status != "success" {
        bail!("Query returned non-success status: {}", resp.status);
    }
    Ok(resp)
}

async fn execute_range(
    target: Arc<ExecutionTarget>,
    expr: String,
    start_ts: String,
    end_ts: String,
    step: String,
) -> Result<PromQueryRangeResponse> {
    let api = MetricsApi::new(&target.client);
    let resp = api.query_range(&expr, &start_ts, &end_ts, &step).await?;
    if resp.status != "success" {
        bail!("Query returned non-success status: {}", resp.status);
    }
    Ok(resp)
}

async fn execute_metric_names(client: &CxClient, pattern: &str) -> Result<Vec<String>> {
    let api = MetricsApi::new(client);
    let resp = api.metric_names().await?;
    if resp.status != "success" {
        bail!("Request returned non-success status: {}", resp.status);
    }
    Ok(resp
        .data
        .into_iter()
        .filter(|n| matches_pattern(n, pattern))
        .collect())
}

async fn execute_labels(client: &CxClient, metric: &str) -> Result<Vec<String>> {
    let api = MetricsApi::new(client);
    let resp = api.labels_for_metric(metric).await?;
    if resp.status != "success" {
        bail!("Request returned non-success status: {}", resp.status);
    }
    Ok(resp.data)
}

// ── Subcommand runners ────────────────────────────────────────────────────────

pub async fn run_query(
    targets: &[Arc<ExecutionTarget>],
    expr: &str,
    time: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Querying metrics (instant)...".dimmed());

    let include_profile = targets.len() > 1;
    let time_ts: Option<String> = time.map(parse_timestamp).transpose()?;
    let expr = expr.to_string();

    let per_profile = fan_out(targets, |t| {
        let e = expr.clone();
        let ts = time_ts.clone();
        async move { execute_instant(t, e, ts).await }
    })
    .await;

    // Merge: convert each profile's response to optionally tagged rows.
    let mut all_rows: Vec<Value> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        all_rows.extend(instant_response_to_rows(&profile, resp, include_profile));
    }
    // The expression decides the result type, so every row has the same shape.
    let raw_samples = all_rows.iter().any(|row| row.get("values").is_some());

    match output {
        OutputFormat::Json => render::render_json(&all_rows)?,
        OutputFormat::Toon => {
            if all_rows.is_empty() {
                println!("[]");
                return Ok(());
            }
            let toon_rows = if raw_samples {
                raw_samples_to_toon_rows(&all_rows, include_profile)
            } else {
                instant_samples_to_toon_rows(&all_rows, include_profile)
            };
            let toon = toon_encode(&toon_rows)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_rows.is_empty() {
                render::print_no_results("No results found.");
                return Ok(());
            }
            if raw_samples {
                render_series_table(&all_rows, include_profile);
                return Ok(());
            }
            let rows: Vec<Vec<String>> = all_rows
                .iter()
                .map(|s| {
                    vec![
                        extract_profile(s),
                        extract_labels(s),
                        extract_instant_value(s),
                    ]
                })
                .collect();
            render::render_table(&["Labels", "Value"], rows, include_profile);
        }
    }

    Ok(())
}

pub async fn run_query_range(
    targets: &[Arc<ExecutionTarget>],
    expr: &str,
    start: &str,
    end: &str,
    step: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Querying metrics (range)...".dimmed());

    let include_profile = targets.len() > 1;
    let start_ts = parse_timestamp(start)?;
    let end_ts = parse_timestamp(end)?;
    let expr = expr.to_string();
    let step = step.to_string();

    let per_profile = fan_out(targets, |t| {
        let e = expr.clone();
        let s = start_ts.clone();
        let en = end_ts.clone();
        let st = step.clone();
        async move { execute_range(t, e, s, en, st).await }
    })
    .await;

    let mut all_rows: Vec<Value> = Vec::new();
    for (profile, resp) in report_errors_and_collect_successes(per_profile)? {
        all_rows.extend(range_series_to_rows(
            &profile,
            resp.data.result,
            include_profile,
        ));
    }

    match output {
        OutputFormat::Json => render::render_json(&all_rows)?,
        OutputFormat::Toon => {
            if all_rows.is_empty() {
                println!("[]");
                return Ok(());
            }
            let toon_rows = range_samples_to_toon_rows(&all_rows, include_profile);
            let toon = toon_encode(&toon_rows)
                .map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_rows.is_empty() {
                render::print_no_results("No results found.");
                return Ok(());
            }
            render_series_table(&all_rows, include_profile);
        }
    }

    Ok(())
}

pub async fn run_search(
    targets: &[Arc<ExecutionTarget>],
    name_pattern: Option<&str>,
    description_pattern: Option<&str>,
    output: OutputFormat,
) -> Result<()> {
    let include_profile = targets.len() > 1;

    if let Some(desc) = description_pattern {
        eprintln!("{}", format!("Searching metrics for: {desc:?}…").dimmed());

        // Semantic search: fan out per target.
        let desc = desc.to_string();
        let per_profile = fan_out(targets, |t| {
            let d = desc.clone();
            async move {
                semantic_metric_lookup(&t.client, &d, 5)
                    .await
                    .map_err(Into::into)
            }
        })
        .await;

        let mut all_results: Vec<(String, SemanticMetricResult)> = Vec::new();
        for (profile, results) in report_errors_and_collect_successes(per_profile)? {
            for r in results {
                all_results.push((profile.clone(), r));
            }
        }

        match output {
            OutputFormat::Json | OutputFormat::Toon => {
                let json_rows: Vec<Value> = all_results
                    .iter()
                    .map(|(profile, r)| {
                        let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
                        if include_profile {
                            if let Value::Object(ref mut m) = v {
                                m.insert("profile".to_string(), Value::String(profile.clone()));
                            }
                        }
                        v
                    })
                    .collect();
                if output == OutputFormat::Toon {
                    render::render_toon(&json_rows)?;
                } else {
                    render::render_json(&json_rows)?;
                }
            }
            OutputFormat::Text => {
                if all_results.is_empty() {
                    render::print_no_results("No matching metrics found.");
                    return Ok(());
                }
                let rows: Vec<Vec<String>> = all_results
                    .iter()
                    .map(|(profile, r)| {
                        vec![
                            profile.clone(),
                            r.metric_name.clone(),
                            r.description.clone(),
                            format!("{:.3}", r.similarity_score),
                        ]
                    })
                    .collect();
                render::render_table(
                    &["Metric name", "Description", "Similarity"],
                    rows,
                    include_profile,
                );
            }
        }
        return Ok(());
    }

    let pattern = match name_pattern {
        Some(p) => p,
        None => bail!("Provide at least one of --name or --description."),
    };

    // Name search: fan out per target.
    eprintln!("{}", "Fetching metric names...".dimmed());
    let pattern = pattern.to_string();
    let per_profile = fan_out(targets, |t| {
        let p = pattern.clone();
        async move { execute_metric_names(&t.client, &p).await }
    })
    .await;

    let mut all_matches: Vec<(String, String)> = Vec::new();
    for (profile, names) in report_errors_and_collect_successes(per_profile)? {
        for n in names {
            all_matches.push((profile.clone(), n));
        }
    }

    match output {
        OutputFormat::Json => {
            let names: Vec<&str> = all_matches.iter().map(|(_, n)| n.as_str()).collect();
            render::render_json(
                &names
                    .iter()
                    .map(|n| Value::String(n.to_string()))
                    .collect::<Vec<_>>(),
            )?;
        }
        OutputFormat::Toon => {
            if all_matches.is_empty() {
                println!("[]");
                return Ok(());
            }
            let rows: Vec<Value> = if include_profile {
                all_matches
                    .iter()
                    .map(|(profile, name)| json!({"profile": profile, "name": name}))
                    .collect()
            } else {
                all_matches
                    .iter()
                    .map(|(_, name)| json!({"name": name}))
                    .collect()
            };
            let toon =
                toon_encode(&rows).map_err(|e| anyhow::anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            if all_matches.is_empty() {
                render::print_no_results("No metrics matched.");
                return Ok(());
            }
            let rows: Vec<Vec<String>> = all_matches
                .iter()
                .map(|(profile, name)| vec![profile.clone(), name.clone()])
                .collect();
            render::render_table(&["Metric name"], rows, include_profile);
        }
    }

    Ok(())
}

pub async fn run_get_labels(
    targets: &[Arc<ExecutionTarget>],
    metric: &str,
    output: OutputFormat,
) -> Result<()> {
    eprintln!("{}", "Fetching labels...".dimmed());

    let include_profile = targets.len() > 1;
    let metric = metric.to_string();
    let per_profile = fan_out(targets, |t| {
        let m = metric.clone();
        async move { execute_labels(&t.client, &m).await }
    })
    .await;

    let mut all_labels: Vec<(String, String)> = Vec::new();
    for (profile, labels) in report_errors_and_collect_successes(per_profile)? {
        for l in labels {
            all_labels.push((profile.clone(), l));
        }
    }

    match output {
        OutputFormat::Json | OutputFormat::Toon => {
            let json_rows: Vec<Value> = if include_profile {
                all_labels
                    .iter()
                    .map(|(profile, label)| json!({"profile": profile, "label": label}))
                    .collect()
            } else {
                all_labels
                    .iter()
                    .map(|(_, label)| json!({"label": label}))
                    .collect()
            };
            if output == OutputFormat::Toon {
                render::render_toon(&json_rows)?;
            } else {
                render::render_json(&json_rows)?;
            }
        }
        OutputFormat::Text => {
            if all_labels.is_empty() {
                render::print_no_results("No labels found.");
                return Ok(());
            }
            render::render_table(&["Label"], labels_text_rows(&all_labels), include_profile);
        }
    }

    Ok(())
}

/// Rows for the labels table. `render_table` always reads the first cell as
/// the profile name (and drops it when single-profile), so each row carries
/// the profile first and the label second.
fn labels_text_rows(all_labels: &[(String, String)]) -> Vec<Vec<String>> {
    all_labels
        .iter()
        .map(|(profile, label)| vec![profile.clone(), label.clone()])
        .collect()
}

#[cfg(test)]
mod tests;
