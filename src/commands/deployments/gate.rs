//! `cx deployments gate --dry-run`: the shadow gate of Olly Deployments
//! (Track G slice 0, CX-79091; design "competitive gaps build" §5 and
//! "GitHub Actions source" §4).
//!
//! After a deploy it reads span metrics of the new and the baseline version
//! from the Coralogix PromQL API, judges them with judge v1
//! ([`super::judge`]), writes "Olly would have blocked: ..." (or "would
//! pass", "could not check") to the job summary, and sends one ops
//! customEvent with `gate.result` and `dryRun = true`.
//!
//! It never blocks: after the flags parse, every outcome exits 0. When the
//! query API cannot answer the result is `inconclusive`, never `pass`.

use std::path::{Path, PathBuf};
use std::time::Duration as StdDuration;

use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use colored::Colorize;
use serde_json::{json, Map, Value};

use super::event::{ci_context, resource_attribute, MAX_TEXT_CHARS};
use super::judge::{judge, Check, JudgeInput, Judgement, Metric, MetricResult, Overall, Rules};
use super::{read_send_key, send};
use crate::api_client::CxClient;
use crate::config::OutputFormat;

const SERVICE_LABEL: &str = "service_name";
const ENVIRONMENT_LABEL: &str = "deployment_environment_name";
const VERSION_LABEL: &str = "service_version";
/// The rollout minutes before the deploy time left out of a sequential baseline.
const ROLLOUT_MINUTES: i64 = 5;
/// Length of a sequential baseline window.
const BASELINE_MINUTES: i64 = 60;
/// The old version still takes this many requests in the new window: concurrent
/// (judge v1 window rules).
const CONCURRENT_MIN_REQUESTS: f64 = 100.0;
/// Most of the deadline kept for sending the gate event after the queries.
const EVENT_RESERVE: StdDuration = StdDuration::from_secs(10);

/// The flags of `cx deployments gate`.
#[derive(Debug, Clone, clap::Args)]
pub struct GateArgs {
    /// Report only, never block (the only mode until the Olly gate API ships).
    /// The command exits 0 for every result.
    #[arg(long, required = true)]
    pub dry_run: bool,
    /// Service name. Default: OTEL_SERVICE_NAME, then service.name in OTEL_RESOURCE_ATTRIBUTES.
    #[arg(long)]
    pub service: Option<String>,
    /// Environment. Default: deployment.environment.name in OTEL_RESOURCE_ATTRIBUTES.
    #[arg(long)]
    pub environment: Option<String>,
    /// The deployed version, as the `service_version` span-metric label
    /// (service.version). Default: service.version in OTEL_RESOURCE_ATTRIBUTES.
    #[arg(long)]
    pub new_version: Option<String>,
    /// The version to compare with. Default: the busiest other version in the
    /// 60 minutes before the deploy.
    #[arg(long)]
    pub baseline_version: Option<String>,
    /// When the deploy finished: `now`, `now-10m` or RFC 3339.
    #[arg(long, default_value = "now")]
    pub deployed_at: String,
    /// Minutes after the deploy left out while the new version warms up.
    #[arg(long, default_value = "5m", value_parser = humantime::parse_duration)]
    pub warmup: StdDuration,
    /// Longest stretch of the new version to judge, after the warm-up.
    #[arg(long, default_value = "30m", value_parser = humantime::parse_duration)]
    pub window: StdDuration,
    /// Wait up to this long for --min-window minutes of the new version
    /// after the warm-up before judging (0s = judge at once).
    #[arg(long, default_value = "0s", value_parser = humantime::parse_duration)]
    pub max_wait: StdDuration,
    /// Minutes of the new version wanted before judging (judge v1 needs 10 samples).
    #[arg(long, default_value = "10m", value_parser = humantime::parse_duration)]
    pub min_window: StdDuration,
    /// Longest run after the wait (queries and the event). At the deadline the
    /// gate stops the queries and reports inconclusive, never pass or fail.
    #[arg(long, default_value = "120s", value_parser = humantime::parse_duration)]
    pub deadline: StdDuration,
    /// File with a team API key that may query metrics (DataQuerying).
    #[arg(long, env = "CX_QUERY_KEY_FILE")]
    pub query_key_file: Option<PathBuf>,
    /// API base URL, such as https://api.eu2.coralogix.com. Default: from --region or the profile.
    #[arg(long)]
    pub api_url: Option<String>,
    /// File with a Send-Your-Data key with the OpsEvents preset, to send the
    /// gate customEvent. Without it no event is sent.
    #[arg(long, env = "CX_SEND_KEY_FILE")]
    pub send_key_file: Option<PathBuf>,
    /// Ingress base URL for the event. Default: from the API URL.
    #[arg(long)]
    pub ingress_url: Option<String>,
    /// Judge this JSON (a judge v1 fixture `input`: baseline/new 1-minute
    /// buckets) instead of querying. For checks and for comparing judges.
    #[arg(long)]
    pub input: Option<PathBuf>,
}

/// A PromQL string literal.
fn prom_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The span-metric selector of the server spans of one service/env.
pub fn selector(service: &str, environment: &str) -> String {
    format!(
        "{SERVICE_LABEL}={}, {ENVIRONMENT_LABEL}={}, span_kind=\"SPAN_KIND_SERVER\"",
        prom_string(service),
        prom_string(environment)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeQueries {
    pub requests: String,
    pub errors: String,
    pub p95: String,
}

/// 1-minute requests, errors and p95 of one version (query_range, step 60s).
pub fn range_queries(selector: &str, version: &str) -> RangeQueries {
    let sel = format!("{selector}, {VERSION_LABEL}={}", prom_string(version));
    RangeQueries {
        requests: format!("sum(increase(calls_total{{{sel}}}[1m]))"),
        errors: format!(
            "sum(increase(calls_total{{{sel}, status_code=\"STATUS_CODE_ERROR\"}}[1m]))"
        ),
        p95: format!(
            "histogram_quantile(0.95, sum by (le) (increase(duration_ms_bucket{{{sel}}}[1m])))"
        ),
    }
}

/// Requests per version over the sequential baseline window (instant query
/// at its end).
pub fn versions_query(selector: &str) -> String {
    format!(
        "sum by ({VERSION_LABEL}) (increase(calls_total{{{selector}, {VERSION_LABEL}!=\"\"}}[{BASELINE_MINUTES}m]))"
    )
}

fn parse_value(v: &Value) -> Option<f64> {
    let n = match v {
        Value::String(s) => s.parse::<f64>().ok()?,
        Value::Number(n) => n.as_f64()?,
        _ => return None,
    };
    n.is_finite().then_some(n)
}

fn series_points(resp: &Value) -> Result<Vec<(i64, Option<f64>)>> {
    if resp["status"] != "success" {
        return Err(anyhow!("PromQL status is {}", resp["status"]));
    }
    let result = resp["data"]["result"]
        .as_array()
        .ok_or_else(|| anyhow!("PromQL response has no data.result"))?;
    let mut points = Vec::new();
    for series in result {
        for pair in series["values"].as_array().into_iter().flatten() {
            let ts = pair[0]
                .as_f64()
                .ok_or_else(|| anyhow!("PromQL point without a timestamp"))?;
            points.push((ts.round() as i64, parse_value(&pair[1])));
        }
    }
    Ok(points)
}

/// The 1-minute samples from `start` to `end` (both included) of one side,
/// from the three range responses. A minute with no point stays `None`.
pub fn side_from_range(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    requests: &Value,
    errors: &Value,
    p95: &Value,
) -> Result<super::judge::Side> {
    let minutes = ((end - start).num_seconds() / 60).max(0) as usize + 1;
    let bucket = |resp: &Value| -> Result<Vec<Option<f64>>> {
        let mut out = vec![None; minutes];
        for (ts, value) in series_points(resp)? {
            let offset = ts - start.timestamp();
            if offset < 0 {
                continue;
            }
            let i = ((offset as f64) / 60.0).round() as usize;
            if let (Some(slot), Some(v)) = (out.get_mut(i), value) {
                *slot = Some(slot.unwrap_or(0.0) + v);
            }
        }
        Ok(out)
    };
    let requests = bucket(requests)?;
    let errors = bucket(errors)?;
    let total: f64 = requests.iter().flatten().sum();
    // A minute with requests but no error series had no errors.
    let error_rate_pct = requests
        .iter()
        .zip(&errors)
        .map(|(r, e)| match r {
            Some(r) if *r > 0.0 => Some(100.0 * e.unwrap_or(0.0) / r),
            _ => None,
        })
        .collect();
    let requests_per_second = requests.iter().map(|r| r.map(|r| r / 60.0)).collect();
    Ok(super::judge::Side {
        requests: total,
        error_rate_pct,
        p95_ms: bucket(p95)?,
        requests_per_second,
    })
}

/// The busiest version other than `new_version` in an instant response.
pub fn pick_baseline(resp: &Value, new_version: &str) -> Option<String> {
    resp["data"]["result"]
        .as_array()?
        .iter()
        .filter_map(|s| {
            let version = s["metric"][VERSION_LABEL].as_str()?;
            let n = parse_value(&s["value"][1])?;
            (version != new_version && n > 0.0).then(|| (version.to_string(), n))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(v, _)| v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Windows {
    pub new_start: DateTime<Utc>,
    pub new_end: DateTime<Utc>,
    pub sequential_start: DateTime<Utc>,
    pub sequential_end: DateTime<Utc>,
}

fn floor_minute(t: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp(t.timestamp() / 60 * 60, 0).unwrap_or(t)
}

/// New: from the deploy plus the warm-up, up to `window`, not past `now`.
/// Sequential baseline: the 60 minutes before the deploy, without the 5
/// rollout minutes.
pub fn plan_windows(
    deployed_at: DateTime<Utc>,
    now: DateTime<Utc>,
    warmup: Duration,
    window: Duration,
) -> Windows {
    let deployed_at = floor_minute(deployed_at);
    let new_start = deployed_at + warmup;
    let new_end = floor_minute(now).min(new_start + window);
    let sequential_end = deployed_at - Duration::minutes(ROLLOUT_MINUTES);
    Windows {
        new_start,
        new_end,
        sequential_start: sequential_end - Duration::minutes(BASELINE_MINUTES),
        sequential_end,
    }
}

/// What the gate found, for the summary, stdout and the event.
#[derive(Debug, Clone, PartialEq)]
pub struct GateReport {
    pub service: String,
    pub environment: String,
    pub new_version: Option<String>,
    pub baseline_version: Option<String>,
    /// `concurrent` (same minutes) or `sequential` (before the deploy).
    pub baseline_mode: Option<String>,
    pub overall: Overall,
    pub judgement: Option<Judgement>,
    /// Why it could not check, for `inconclusive` without a judgement.
    pub problem: Option<String>,
}

impl GateReport {
    pub fn judged(
        service: &str,
        environment: &str,
        new_version: &str,
        baseline_version: &str,
        baseline_mode: &str,
        judgement: Judgement,
    ) -> Self {
        Self {
            service: service.into(),
            environment: environment.into(),
            new_version: Some(new_version.into()),
            baseline_version: Some(baseline_version.into()),
            baseline_mode: Some(baseline_mode.into()),
            overall: judgement.overall,
            judgement: Some(judgement),
            problem: None,
        }
    }

    pub fn could_not_check(
        service: &str,
        environment: &str,
        new_version: Option<&str>,
        problem: &str,
    ) -> Self {
        Self {
            service: service.into(),
            environment: environment.into(),
            new_version: new_version.map(Into::into),
            baseline_version: None,
            baseline_mode: None,
            overall: Overall::Inconclusive,
            judgement: None,
            problem: Some(problem.into()),
        }
    }
}

fn fmt_value(metric: Metric, v: Option<f64>) -> String {
    match v {
        None => "no data".into(),
        Some(v) => match metric {
            Metric::ErrorRate => format!("{v:.2}"),
            Metric::P95 if v < 10.0 => format!("{v:.2}"),
            Metric::P95 => format!("{v:.0}"),
            Metric::Throughput => format!("{v:.2}"),
        },
    }
}

fn change(check: &Check) -> String {
    format!(
        "{} {} → {}{}",
        check.metric.label(),
        fmt_value(check.metric, check.baseline),
        fmt_value(check.metric, check.new),
        check.metric.unit()
    )
}

/// The one line for the summary and the console.
pub fn headline(report: &GateReport) -> String {
    match (report.overall, &report.judgement) {
        (Overall::Fail, Some(j)) => {
            let failed: Vec<String> = j
                .checks
                .iter()
                .filter(|c| c.result == MetricResult::Fail)
                .map(change)
                .collect();
            format!("Olly would have blocked: {}", failed.join("; "))
        }
        (Overall::Pass, _) => "Olly would pass: no check failed (judge v1)".into(),
        (Overall::Warn, Some(j)) => {
            let warned: Vec<String> = j
                .checks
                .iter()
                .filter(|c| c.result == MetricResult::Warn)
                .map(change)
                .collect();
            format!(
                "Olly would pass, with a warning: {} (below the floor, judge v1)",
                warned.join("; ")
            )
        }
        (_, Some(j)) => {
            let missing: Vec<&str> = j
                .checks
                .iter()
                .filter(|c| c.result == MetricResult::NoData)
                .map(|c| c.metric.label())
                .collect();
            format!(
                "Olly could not check: no data for {} ({} of {} checks)",
                missing.join(", "),
                missing.len(),
                j.checks.len()
            )
        }
        (_, None) => format!(
            "Olly could not check: {}",
            report.problem.as_deref().unwrap_or("unknown problem")
        ),
    }
}

/// The job summary block (GitHub Markdown).
pub fn summary_markdown(report: &GateReport) -> String {
    let mut md = format!(
        "### Olly gate (dry run, never blocks): {} / {}\n\n**{}**\n\n",
        report.service,
        report.environment,
        headline(report)
    );
    if let Some(j) = &report.judgement {
        let base = report.baseline_version.as_deref().unwrap_or("?");
        let new = report.new_version.as_deref().unwrap_or("?");
        md.push_str(&format!(
            "| Check | Baseline ({base}) | New ({new}) | p | Result |\n|---|---|---|---|---|\n"
        ));
        for c in &j.checks {
            let p = c.p.map(|p| format!("{p:.4}")).unwrap_or_else(|| "–".into());
            md.push_str(&format!(
                "| {} | {}{} | {}{} | {p} | {} |\n",
                c.metric.label(),
                fmt_value(c.metric, c.baseline),
                if c.baseline.is_some() {
                    c.metric.unit()
                } else {
                    ""
                },
                fmt_value(c.metric, c.new),
                if c.new.is_some() { c.metric.unit() } else { "" },
                c.result.label()
            ));
        }
        md.push_str(&format!(
            "\nBaseline: version {base}, {}. Spec {}: one-sided Mann-Whitney U at 98 % \
             confidence plus effect floors.\n",
            match report.baseline_mode.as_deref() {
                Some("concurrent") => "the same minutes (concurrent)",
                _ => "the 60 minutes before the deploy (sequential)",
            },
            j.spec
        ));
    }
    md.push_str("\nInconclusive is never a pass. This step never fails the job.\n");
    md
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The key of a check in the shared gate event contract (the Argo Rollouts
/// shadow gate uses the same names).
fn check_key(metric: Metric) -> &'static str {
    match metric {
        Metric::ErrorRate => "error_rate",
        Metric::P95 => "p95_latency",
        Metric::Throughput => "throughput",
    }
}

/// A check result in the contract's words: warn does not fail (pass), no
/// data cannot decide (inconclusive). `outcome` keeps the judge v1 result.
fn contract_result(result: MetricResult) -> &'static str {
    match result {
        MetricResult::Pass | MetricResult::Warn => "pass",
        MetricResult::Fail => "fail",
        MetricResult::NoData => "inconclusive",
    }
}

/// The overall in the contract's words (see [`contract_result`]).
fn contract_overall(overall: Overall) -> &'static str {
    match overall {
        Overall::Pass | Overall::Warn => "pass",
        Overall::Fail => "fail",
        Overall::Inconclusive => "inconclusive",
    }
}

fn number_text(v: Option<f64>) -> Value {
    v.map_or(Value::Null, |v| Value::String(format!("{v}")))
}

/// The `CreateOpsEventRequest` body of the gate customEvent, in the gate
/// event contract shared with the Argo Rollouts shadow gate: ops-events
/// stores `attributes.additional` flattened, so readers find
/// `$d.attributes.gate.result`, `.dryRun` and `.checks.<key>.result`.
pub fn event_body(
    report: &GateReport,
    env: &dyn Fn(&str) -> Option<String>,
    now: DateTime<Utc>,
) -> Value {
    let verdict = match report.overall {
        Overall::Fail => "would have blocked",
        Overall::Pass | Overall::Warn => "would pass",
        Overall::Inconclusive => "could not check",
    };
    let line = headline(report);
    let detail = line.split_once(": ").map(|(_, d)| d).unwrap_or(&line);
    let description = truncate_chars(
        &format!(
            "Olly gate (dry run, never blocks): {verdict} {} {} in {}: {detail}",
            report.service,
            report.new_version.as_deref().unwrap_or("?"),
            report.environment
        ),
        MAX_TEXT_CHARS,
    );
    let mut checks = Map::new();
    for c in report.judgement.iter().flat_map(|j| j.checks.iter()) {
        checks.insert(
            check_key(c.metric).into(),
            json!({
                "result": contract_result(c.result),
                "outcome": c.result,
                "value": number_text(c.new),
                "baseline": number_text(c.baseline),
                "p": number_text(c.p),
            }),
        );
    }
    let ci = ci_context(env);
    let mut gate = Map::new();
    // The shared contract has pass / fail / inconclusive: a warn does not
    // fail. `outcome` keeps the judge v1 overall.
    gate.insert("result".into(), json!(contract_overall(report.overall)));
    gate.insert("outcome".into(), json!(report.overall.as_str()));
    gate.insert("dryRun".into(), json!(true));
    gate.insert("name".into(), json!("olly-shadow-gate"));
    gate.insert("source".into(), json!("cx-cli"));
    gate.insert("spec".into(), json!(super::judge::SPEC));
    gate.insert("reason".into(), json!(line));
    for (key, value) in [
        ("revision", &report.new_version),
        ("baselineVersion", &report.baseline_version),
        ("baselineMode", &report.baseline_mode),
        ("commit", &ci.revision),
        ("pipeline", &ci.pipeline),
    ] {
        if let Some(v) = value {
            gate.insert(key.into(), json!(v));
        }
    }
    if ci.run_id.is_some() || ci.run_url.is_some() {
        gate.insert(
            "run".into(),
            json!({ "id": ci.run_id.unwrap_or_default(), "url": ci.run_url.unwrap_or_default() }),
        );
    }
    gate.insert("checks".into(), Value::Object(checks));
    json!({
        "opsEvent": {
            "timestamp": now.to_rfc3339_opts(SecondsFormat::Secs, true),
            "description": description,
            "attributes": {
                "service": { "name": report.service },
                "environment": report.environment,
                "additional": { "gate": Value::Object(gate) },
            },
            "customEvent": { "title": "gate.result" },
        }
    })
}

/// What `cx deployments gate` needs besides its flags.
pub struct GateOptions<'a> {
    pub args: &'a GateArgs,
    /// API base URL (from --api-url, --region or the profile), if known.
    pub api_url: Option<String>,
    /// Why the event may not be sent (a read-only profile), if so.
    pub send_blocked: Option<String>,
    pub output: OutputFormat,
    pub http_timeout: Option<StdDuration>,
}

fn non_empty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

async fn query_range(
    client: &CxClient,
    expr: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Value> {
    let (start, end) = (start.timestamp().to_string(), end.timestamp().to_string());
    client
        .get::<Value>(
            "/metrics/api/v1/query_range",
            &[
                ("query", expr),
                ("start", &start),
                ("end", &end),
                ("step", "60"),
            ],
        )
        .await
        .map_err(|e| anyhow!("{e}"))
}

async fn read_side(
    client: &CxClient,
    selector: &str,
    version: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<super::judge::Side> {
    let q = range_queries(selector, version);
    let requests = query_range(client, &q.requests, start, end).await?;
    let errors = query_range(client, &q.errors, start, end).await?;
    let p95 = query_range(client, &q.p95, start, end).await?;
    side_from_range(start, end, &requests, &errors, &p95)
}

struct Target<'a> {
    service: &'a str,
    environment: &'a str,
    new_version: &'a str,
}

/// Queries both sides and judges. Any query failure is an error (the caller
/// turns it into `inconclusive`).
async fn check(
    client: &CxClient,
    target: &Target<'_>,
    baseline_version: Option<&str>,
    windows: Windows,
) -> Result<GateReport> {
    let sel = selector(target.service, target.environment);
    let baseline = match baseline_version {
        Some(v) => v.to_string(),
        None => {
            let end = windows.sequential_end.timestamp().to_string();
            let resp = client
                .get::<Value>(
                    "/metrics/api/v1/query",
                    &[("query", &versions_query(&sel)), ("time", &end)],
                )
                .await
                .map_err(|e| anyhow!("{e}"))?;
            match pick_baseline(&resp, target.new_version) {
                Some(v) => v,
                None => {
                    return Ok(GateReport::could_not_check(
                        target.service,
                        target.environment,
                        Some(target.new_version),
                        "no previous version had traffic in the 60 minutes before the deploy",
                    ))
                }
            }
        }
    };
    let rules = Rules::default();
    let new = read_side(
        client,
        &sel,
        target.new_version,
        windows.new_start,
        windows.new_end,
    )
    .await?;
    // Concurrent when the baseline still serves in the new window (canary).
    let same_minutes =
        read_side(client, &sel, &baseline, windows.new_start, windows.new_end).await?;
    let concurrent = same_minutes.requests >= CONCURRENT_MIN_REQUESTS;
    let (base, mode) = if concurrent {
        (same_minutes, "concurrent")
    } else {
        (
            read_side(
                client,
                &sel,
                &baseline,
                windows.sequential_start,
                windows.sequential_end,
            )
            .await?,
            "sequential",
        )
    };
    let judgement = judge(
        &JudgeInput {
            baseline: base,
            candidate: new,
        },
        &rules,
    );
    Ok(GateReport::judged(
        target.service,
        target.environment,
        target.new_version,
        &baseline,
        mode,
        judgement,
    ))
}

fn ingress_for(args: &GateArgs, api_url: Option<&str>) -> Option<String> {
    args.ingress_url
        .clone()
        .or_else(|| super::api::ingress_endpoint(api_url?).ok())
}

/// The end of the deadline kept for the event: a quarter of the deadline, at
/// most [`EVENT_RESERVE`]. The queries stop this long before the deadline.
fn event_reserve(deadline: StdDuration) -> StdDuration {
    EVENT_RESERVE.min(deadline / 4)
}

/// The problem of a gate stopped by `--deadline`.
fn deadline_problem(deadline: StdDuration) -> String {
    format!(
        "deadline reached after {} (--deadline): the queries were stopped",
        humantime::format_duration(deadline)
    )
}

/// Evaluates the gate. `deadline_at` starts at the call and restarts after
/// the wait for metrics; the queries stop before it.
async fn evaluate(
    opts: &GateOptions<'_>,
    env: &dyn Fn(&str) -> Option<String>,
    deadline_at: &mut tokio::time::Instant,
) -> GateReport {
    let args = opts.args;
    let service = non_empty(args.service.clone())
        .or_else(|| non_empty(env("OTEL_SERVICE_NAME")))
        .or_else(|| resource_attribute(env, "service.name"))
        .unwrap_or_default();
    let environment = non_empty(args.environment.clone())
        .or_else(|| resource_attribute(env, "deployment.environment.name"))
        .unwrap_or_default();
    let new_version =
        non_empty(args.new_version.clone()).or_else(|| resource_attribute(env, "service.version"));
    let fail = |problem: String| {
        GateReport::could_not_check(&service, &environment, new_version.as_deref(), &problem)
    };
    if service.is_empty() || environment.is_empty() {
        return fail("no service or environment: pass --service and --environment".into());
    }

    if let Some(path) = &args.input {
        let parsed = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read --input {}", path.display()))
            .and_then(|t| {
                serde_json::from_str::<JudgeInput>(&t).context("--input is not judge input")
            });
        return match parsed {
            Ok(input) => GateReport::judged(
                &service,
                &environment,
                new_version.as_deref().unwrap_or("new"),
                args.baseline_version.as_deref().unwrap_or("baseline"),
                "input",
                judge(&input, &Rules::default()),
            ),
            Err(e) => fail(format!("{e:#}")),
        };
    }

    let Some(new_version) = new_version.clone() else {
        return fail("no new version: pass --new-version (the service_version label)".into());
    };
    let Some(api_url) = opts.api_url.as_deref() else {
        return fail("no API URL: pass --api-url or --region".into());
    };
    let Some(key_file) = args.query_key_file.as_deref() else {
        return fail(
            "no query key: pass --query-key-file (a team key that may query metrics)".into(),
        );
    };
    let key = match read_send_key(key_file) {
        Ok(k) => k,
        Err(e) => return fail(e.to_string().replace("send key", "query key")),
    };
    let deployed_at = match crate::time::parse_datetime_at(&args.deployed_at, Utc::now()) {
        Ok(t) => t,
        Err(e) => return fail(format!("--deployed-at: {e}")),
    };
    let to_chrono = |d: StdDuration| Duration::from_std(d).unwrap_or(Duration::zero());
    let ready_at = deployed_at + to_chrono(args.warmup) + to_chrono(args.min_window);
    let wait = (ready_at - Utc::now())
        .to_std()
        .unwrap_or_default()
        .min(args.max_wait);
    if !wait.is_zero() {
        eprintln!(
            "{}",
            format!(
                "Waiting {} s for the new version's metrics...",
                wait.as_secs()
            )
            .dimmed()
        );
        tokio::time::sleep(wait).await;
        *deadline_at = tokio::time::Instant::now() + args.deadline;
    }
    let windows = plan_windows(
        deployed_at,
        Utc::now(),
        to_chrono(args.warmup),
        to_chrono(args.window),
    );
    let client = match CxClient::with_timeout(
        api_url,
        &key,
        opts.http_timeout.or(Some(StdDuration::from_secs(30))),
    ) {
        Ok(c) => c,
        Err(e) => return fail(format!("the Coralogix query API failed: {e}")),
    };
    let target = Target {
        service: &service,
        environment: &environment,
        new_version: &new_version,
    };
    let query_deadline = *deadline_at - event_reserve(args.deadline);
    match tokio::time::timeout_at(
        query_deadline,
        check(&client, &target, args.baseline_version.as_deref(), windows),
    )
    .await
    {
        Ok(Ok(report)) => report,
        Ok(Err(e)) => fail(format!("the Coralogix query API failed: {e:#}")),
        // Dropping the check future cancels the in-flight requests.
        Err(_) => fail(deadline_problem(args.deadline)),
    }
}

fn append_summary(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    f.write_all(text.as_bytes())?;
    Ok(())
}

/// Runs the gate. Returns `Ok` for every result: the dry run never blocks.
pub async fn run_gate(opts: GateOptions<'_>) -> Result<()> {
    let env = |key: &str| std::env::var(key).ok();
    let mut deadline_at = tokio::time::Instant::now() + opts.args.deadline;
    let report = evaluate(&opts, &env, &mut deadline_at).await;
    let line = headline(&report);

    if let Some(path) = non_empty(env("GITHUB_STEP_SUMMARY")) {
        if let Err(e) = append_summary(Path::new(&path), &summary_markdown(&report)) {
            eprintln!(
                "{}",
                format!("warning: job summary not written: {e:#}").yellow()
            );
        }
    }

    let mut event_id: Option<String> = None;
    match (&opts.args.send_key_file, opts.args.input.is_some()) {
        (Some(_), false) if opts.send_blocked.is_some() => eprintln!(
            "{}",
            format!(
                "warning: gate event not sent: {}",
                opts.send_blocked.as_deref().unwrap_or_default()
            )
            .yellow()
        ),
        (Some(key_file), false) => {
            let body = event_body(&report, &env, Utc::now());
            let sent = match (
                ingress_for(opts.args, opts.api_url.as_deref()),
                read_send_key(key_file),
            ) {
                (Some(url), Ok(key)) => {
                    let left = deadline_at.saturating_duration_since(tokio::time::Instant::now());
                    let http_timeout = opts
                        .http_timeout
                        .unwrap_or(StdDuration::from_secs(30))
                        .min(left);
                    tokio::time::timeout_at(
                        deadline_at,
                        send(&url, &key, &body, Some(http_timeout)),
                    )
                    .await
                    .unwrap_or_else(|_| Err(anyhow!("deadline reached (--deadline)")))
                }
                (None, _) => Err(anyhow!("no ingress URL: pass --ingress-url or --region")),
                (_, Err(e)) => Err(e),
            };
            match sent {
                Ok(id) => event_id = Some(id),
                Err(e) => eprintln!(
                    "{}",
                    format!("warning: gate event not sent: {e:#}").yellow()
                ),
            }
        }
        (None, false) => eprintln!("{}", "No --send-key-file: gate event not sent.".dimmed()),
        _ => {}
    }

    let checks: Vec<Value> = report
        .judgement
        .iter()
        .flat_map(|j| j.checks.iter())
        .map(|c| json!({"metric": c.metric, "result": c.result, "baseline": c.baseline, "new": c.new, "p": c.p}))
        .collect();
    let row = json!({
        "result": report.overall.as_str(),
        "dryRun": true,
        "summary": line,
        "service": report.service,
        "environment": report.environment,
        "newVersion": report.new_version,
        "baselineVersion": report.baseline_version,
        "baselineMode": report.baseline_mode,
        "checks": checks,
        "eventId": event_id,
    });
    match opts.output {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&row)?),
        OutputFormat::Toon => {
            let toon = toon_format::encode_default(&row)
                .map_err(|e| anyhow!("TOON encoding failed: {e}"))?;
            println!("{toon}");
        }
        OutputFormat::Text => {
            println!("{line}");
            if let Some(j) = &report.judgement {
                for c in &j.checks {
                    println!(
                        "  {:<10} {:<8} {}",
                        c.metric.label(),
                        c.result.label(),
                        change(c)
                    );
                }
            }
            println!("Dry run: this gate never blocks.");
        }
    }
    Ok(())
}
