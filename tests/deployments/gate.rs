//! `cx deployments gate --dry-run` (Olly Deployments Track G slice 0,
//! CX-79091): judge v1 against the shared golden fixtures, the PromQL reads,
//! the job summary, the gate customEvent, and "inconclusive, exit 0" when the
//! query API is down. No real network.

use std::path::Path;

use assert_cmd::Command;
use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use coralogix_cli::commands::deployments::gate::{
    event_body, headline, pick_baseline, plan_windows, range_queries, selector, side_from_range,
    summary_markdown, GateReport, Windows,
};
use coralogix_cli::commands::deployments::judge::{
    judge, mann_whitney_u, Alternative, JudgeInput, Metric, MetricResult, Overall, Rules,
};

// ── golden fixtures (AC-G0-5, AC-GB14-1..3) ─────────────────────────

fn fixtures() -> Value {
    let path = format!(
        "{}/tests/deployments/golden/judge-v1-fixtures.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn metric_key(metric: Metric) -> &'static str {
    match metric {
        Metric::ErrorRate => "errorRate",
        Metric::P95 => "p95",
        Metric::Throughput => "throughput",
    }
}

fn result_key(result: MetricResult) -> &'static str {
    match result {
        MetricResult::Pass => "pass",
        MetricResult::Warn => "warn",
        MetricResult::Fail => "fail",
        MetricResult::NoData => "noData",
    }
}

fn case(name: &str) -> Value {
    fixtures()["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no fixture {name}"))
        .clone()
}

#[test]
fn judge_v1_matches_every_golden_fixture() {
    let doc = fixtures();
    assert_eq!(doc["spec"], "judge-v1");
    let tolerance = doc["tolerance"]["p"].as_f64().expect("tolerance");
    assert!(tolerance <= 1e-6);
    let cases = doc["cases"].as_array().expect("cases");
    assert!(cases.len() >= 10, "fixture set too small");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let input: JudgeInput =
            serde_json::from_value(case["input"].clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let got = judge(&input, &Rules::default());
        let want = &case["expected"];
        assert_eq!(
            got.overall.as_str(),
            want["overall"].as_str().expect("overall"),
            "{name}: overall"
        );
        for check in &got.checks {
            let key = metric_key(check.metric);
            assert_eq!(
                result_key(check.result),
                want["metrics"][key],
                "{name}: {key} result"
            );
            match (check.p, want["p"][key].as_f64()) {
                (Some(p), Some(wp)) => assert!(
                    (p - wp).abs() < tolerance,
                    "{name}: {key} p {p} vs SciPy {wp}"
                ),
                (None, None) => {}
                other => panic!("{name}: {key} p mismatch {other:?}"),
            }
        }
    }
}

#[test]
fn mann_whitney_u_matches_every_scipy_reference() {
    let doc = fixtures();
    for c in doc["mannWhitneyU"].as_array().expect("mannWhitneyU") {
        let nums = |k: &str| -> Vec<f64> {
            c[k].as_array()
                .expect("array")
                .iter()
                .map(|v| v.as_f64().expect("number"))
                .collect()
        };
        let alternative = match c["alternative"].as_str() {
            Some("greater") => Alternative::Greater,
            Some("less") => Alternative::Less,
            other => panic!("alternative {other:?}"),
        };
        let p = mann_whitney_u(&nums("x"), &nums("y"), alternative);
        let want = c["p"].as_f64().expect("p");
        assert!((p - want).abs() < 1e-9, "{}: p {p} vs {want}", c["name"]);
    }
}

#[test]
fn fixture_thresholds_are_the_built_in_rules() {
    let t = &fixtures()["thresholds"];
    let r = Rules::default();
    assert_eq!(t["confidence"].as_f64(), Some(r.confidence));
    assert_eq!(t["minSamples"].as_u64(), Some(r.min_samples as u64));
    assert_eq!(t["minRequests"].as_f64(), Some(r.min_requests));
    assert_eq!(
        t["errorRate"]["minDeltaPp"].as_f64(),
        Some(r.error_rate_min_delta_pp)
    );
    assert_eq!(
        t["errorRate"]["minRelative"].as_f64(),
        Some(r.error_rate_min_relative)
    );
    assert_eq!(t["p95"]["minDeltaMs"].as_f64(), Some(r.p95_min_delta_ms));
    assert_eq!(t["p95"]["minRelative"].as_f64(), Some(r.p95_min_relative));
    assert_eq!(
        t["throughput"]["maxRelative"].as_f64(),
        Some(r.throughput_max_relative)
    );
}

#[test]
fn the_fixture_set_covers_each_outcome() {
    assert_eq!(case("regression")["expected"]["overall"], "fail");
    assert_eq!(case("normal")["expected"]["overall"], "pass");
    assert_eq!(case("few-requests")["expected"]["overall"], "inconclusive");
    assert_eq!(
        case("effect-floor-error-rate")["expected"]["metrics"]["errorRate"],
        "warn"
    );
    assert_eq!(case("fail-beats-no-data")["expected"]["overall"], "fail");
    assert_eq!(
        case("effect-floor-error-rate")["expected"]["overall"],
        "warn"
    );
}

/// Strict missing-data rule (28.12): one metric without data is enough to
/// make the check inconclusive; honest incomplete, never a false pass.
#[test]
fn one_metric_without_data_is_inconclusive_never_pass() {
    let case = case("one-metric-no-data");
    assert_eq!(case["expected"]["overall"], "inconclusive");
    let report = fixture_report("one-metric-no-data");
    assert_eq!(report.overall, Overall::Inconclusive);
    assert_eq!(
        headline(&report),
        "Olly could not check: no data for p95 (1 of 3 checks)"
    );
}

// ── PromQL reads ────────────────────────────────────────────────────

#[test]
fn selector_escapes_quotes_and_backslashes() {
    assert_eq!(
        selector("lab-shop-gha", "prod\"uction\\x"),
        r#"service_name="lab-shop-gha", deployment_environment_name="prod\"uction\\x", span_kind="SPAN_KIND_SERVER""#
    );
}

#[test]
fn range_queries_use_one_minute_buckets_of_span_metrics() {
    let q = range_queries(&selector("s", "e"), "13");
    let sel = r#"service_name="s", deployment_environment_name="e", span_kind="SPAN_KIND_SERVER", service_version="13""#;
    assert_eq!(
        q.requests,
        format!("sum(increase(calls_total{{{sel}}}[1m]))")
    );
    assert_eq!(
        q.errors,
        format!("sum(increase(calls_total{{{sel}, status_code=\"STATUS_CODE_ERROR\"}}[1m]))")
    );
    assert_eq!(
        q.p95,
        format!(
            "histogram_quantile(0.95, sum by (le) (increase(duration_ms_bucket{{{sel}}}[1m])))"
        )
    );
}

fn at(min: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 28, 18, 0, 0)
        .single()
        .expect("time")
        + Duration::minutes(min)
}

#[test]
fn side_from_range_buckets_by_minute_and_keeps_gaps() {
    let start = at(0);
    let end = at(4);
    let series = |vals: &[(i64, &str)]| {
        json!({"status":"success","data":{"resultType":"matrix","result":[{"metric":{},
            "values": vals.iter().map(|(m, v)| json!([at(*m).timestamp(), v])).collect::<Vec<_>>()}]}})
    };
    let requests = series(&[(0, "120"), (1, "118"), (3, "121"), (4, "119")]);
    let errors = json!({"status":"success","data":{"resultType":"matrix","result":[]}});
    let p95 = series(&[(0, "290.5"), (1, "NaN"), (3, "288"), (4, "301")]);
    let side = side_from_range(start, end, &requests, &errors, &p95).expect("parses");
    assert_eq!(side.requests, 478.0);
    // No error series: 0 % in every minute with requests, none in the gap.
    assert_eq!(
        side.error_rate_pct,
        vec![Some(0.0), Some(0.0), None, Some(0.0), Some(0.0)]
    );
    assert_eq!(
        side.p95_ms,
        vec![Some(290.5), None, None, Some(288.0), Some(301.0)]
    );
    assert_eq!(side.requests_per_second[0], Some(2.0));
    assert_eq!(side.requests_per_second[2], None);
}

#[test]
fn error_rate_is_errors_over_requests_per_minute_in_percent() {
    let start = at(0);
    let one = |v: &str| {
        json!({"status":"success","data":{"resultType":"matrix","result":[{"metric":{},
            "values": [[at(0).timestamp(), v]]}]}})
    };
    let side = side_from_range(start, start, &one("120"), &one("24"), &one("300")).expect("parses");
    assert_eq!(side.error_rate_pct, vec![Some(20.0)]);
}

#[test]
fn baseline_is_the_busiest_other_version() {
    let resp = json!({"status":"success","data":{"resultType":"vector","result":[
        {"metric":{"service_version":"13"},"value":[0,"900"]},
        {"metric":{"service_version":"12"},"value":[0,"7000"]},
        {"metric":{"service_version":"11"},"value":[0,"300"]}]}});
    assert_eq!(pick_baseline(&resp, "13").as_deref(), Some("12"));
    assert_eq!(pick_baseline(&resp, "12").as_deref(), Some("13"));
    let only_new = json!({"status":"success","data":{"resultType":"vector","result":[
        {"metric":{"service_version":"13"},"value":[0,"900"]}]}});
    assert_eq!(pick_baseline(&only_new, "13"), None);
}

#[test]
fn windows_skip_the_warm_up_and_stop_at_now() {
    let w = plan_windows(at(0), at(40), Duration::minutes(5), Duration::minutes(30));
    assert_eq!(
        w,
        Windows {
            new_start: at(5),
            new_end: at(35),
            sequential_start: at(-65),
            sequential_end: at(-5),
        }
    );
    let early = plan_windows(at(0), at(12), Duration::minutes(5), Duration::minutes(30));
    assert_eq!(early.new_end, at(12));
}

// ── summary and event ───────────────────────────────────────────────

fn fixture_report(name: &str) -> GateReport {
    let input: JudgeInput = serde_json::from_value(case(name)["input"].clone()).expect("input");
    GateReport::judged(
        "lab-shop-gha",
        "production",
        "13",
        "12",
        "sequential",
        judge(&input, &Rules::default()),
    )
}

#[test]
fn a_regression_reads_would_have_blocked() {
    let report = fixture_report("regression");
    assert_eq!(report.overall, Overall::Fail);
    let line = headline(&report);
    assert!(
        line.starts_with("Olly would have blocked: error rate "),
        "{line}"
    );
    let md = summary_markdown(&report);
    assert!(md.contains("dry run, never blocks"), "{md}");
    assert!(md.contains("Olly would have blocked"), "{md}");
    assert!(md.contains("| error rate |"), "{md}");
    assert!(md.contains("FAIL"), "{md}");
}

#[test]
fn a_pass_reads_would_pass() {
    let report = fixture_report("normal");
    assert_eq!(
        headline(&report),
        "Olly would pass: no check failed (judge v1)"
    );
}

#[test]
fn a_warn_reads_would_pass_and_names_the_warning() {
    let report = fixture_report("effect-floor-error-rate");
    assert_eq!(report.overall, Overall::Warn);
    assert!(
        headline(&report).starts_with("Olly would pass, with a warning: error rate "),
        "{}",
        headline(&report)
    );
    let body = event_body(&report, &|_| None, at(0));
    let gate = &body["opsEvent"]["attributes"]["additional"]["gate"];
    // The shared contract has pass / fail / inconclusive: a warn does not fail.
    assert_eq!(gate["result"], "pass");
    assert_eq!(gate["outcome"], "warn");
}

#[test]
fn an_api_failure_is_inconclusive_never_pass() {
    let report = GateReport::could_not_check(
        "lab-shop-gha",
        "production",
        Some("13"),
        "the Coralogix query API failed: HTTP 503",
    );
    assert_eq!(report.overall, Overall::Inconclusive);
    assert_eq!(
        headline(&report),
        "Olly could not check: the Coralogix query API failed: HTTP 503"
    );
}

#[test]
fn the_event_follows_the_shared_gate_contract() {
    let report = fixture_report("regression");
    let env = |key: &str| match key {
        "GITHUB_SHA" => Some("9b1283e3f0c4d5e6a7b8c9d0e1f2a3b4c5d6e7f8".to_string()),
        "GITHUB_WORKFLOW" => Some("deploy-gha".to_string()),
        "GITHUB_RUN_ID" => Some("52281484295".to_string()),
        "GITHUB_RUN_ATTEMPT" => Some("1".to_string()),
        "GITHUB_SERVER_URL" => Some("https://github.com".to_string()),
        "GITHUB_REPOSITORY" => Some("coralogix-labs/olly-deployments-github-lab".to_string()),
        _ => None,
    };
    let body = event_body(&report, &env, at(0));
    let ev = &body["opsEvent"];
    assert_eq!(ev["customEvent"], json!({"title": "gate.result"}));
    assert_eq!(ev["timestamp"], "2026-12-28T18:00:00Z");
    assert_eq!(ev["attributes"]["service"]["name"], "lab-shop-gha");
    assert_eq!(ev["attributes"]["environment"], "production");
    let gate = &ev["attributes"]["additional"]["gate"];
    assert_eq!(gate["result"], "fail");
    assert_eq!(gate["dryRun"], true);
    assert_eq!(gate["name"], "olly-shadow-gate");
    assert_eq!(gate["source"], "cx-cli");
    assert_eq!(gate["spec"], "judge-v1");
    assert_eq!(gate["revision"], "13");
    assert_eq!(gate["baselineVersion"], "12");
    assert_eq!(gate["baselineMode"], "sequential");
    assert_eq!(gate["commit"], "9b1283e3f0c4d5e6a7b8c9d0e1f2a3b4c5d6e7f8");
    assert_eq!(gate["pipeline"], "deploy-gha");
    assert_eq!(gate["run"]["id"], "52281484295-1");
    assert!(gate["run"]["url"]
        .as_str()
        .expect("url")
        .contains("/actions/runs/52281484295"));
    let er = &gate["checks"]["error_rate"];
    assert_eq!(er["result"], "fail");
    assert_eq!(er["outcome"], "fail");
    assert!(er["value"].as_str().expect("text").parse::<f64>().is_ok());
    assert_eq!(gate["checks"]["p95_latency"]["result"], "pass");
    assert!(gate["checks"]["throughput"].is_object());
    let desc = ev["description"].as_str().expect("description");
    assert!(
        desc.starts_with(
            "Olly gate (dry run, never blocks): would have blocked lab-shop-gha 13 in production"
        ),
        "{desc}"
    );
    assert!(desc.chars().count() <= 256);
}

#[test]
fn warn_and_no_data_map_to_the_contract_words() {
    let report = fixture_report("one-metric-no-data");
    let body = event_body(&report, &|_| None, at(0));
    let checks = &body["opsEvent"]["attributes"]["additional"]["gate"]["checks"];
    assert_eq!(checks["p95_latency"]["result"], "inconclusive");
    assert_eq!(checks["p95_latency"]["outcome"], "noData");
    assert_eq!(checks["p95_latency"]["p"], Value::Null);
    let warn = fixture_report("effect-floor-error-rate");
    let body = event_body(&warn, &|_| None, at(0));
    let er = &body["opsEvent"]["attributes"]["additional"]["gate"]["checks"]["error_rate"];
    assert_eq!(er["result"], "pass");
    assert_eq!(er["outcome"], "warn");
}

// ── the command, end to end against mocks ───────────────────────────

/// A fresh directory under the system temp dir (no tempfile crate here).
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tempdir() -> TempDir {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cx-gate-test-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    TempDir(dir)
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let p = dir.join(name);
    std::fs::write(&p, text).expect("write");
    p.display().to_string()
}

fn gate_cmd(api: &str, ingress: &str, dir: &Path, summary: &str) -> Command {
    let query_key = write(dir, "query.key", "query-key-value\n");
    let send_key = write(dir, "send.key", "send-key-value\n");
    let mut cmd = Command::cargo_bin("cx").expect("binary");
    // CX_HOME keeps the CLI off the real ~/.cx and the OS keyring (a
    // keyring call can block on a CI runner).
    cmd.env("CX_HOME", dir)
        .env("GITHUB_STEP_SUMMARY", summary)
        .env_remove("CX_API_KEY")
        .env_remove("CX_REGION")
        .env_remove("CX_PROFILE")
        .env_remove("GITHUB_SHA")
        .args([
            "deployments",
            "gate",
            "--dry-run",
            "--service",
            "lab-shop-gha",
            "--environment",
            "production",
            "--new-version",
            "13",
            "--baseline-version",
            "12",
            "--deployed-at",
            "now-20m",
            "--warmup",
            "1m",
            "--window",
            "15m",
            "--api-url",
            api,
            "--ingress-url",
            ingress,
            "--query-key-file",
            &query_key,
            "--send-key-file",
            &send_key,
            "-o",
            "json",
        ]);
    cmd
}

/// Range responses with `minutes` one-minute points ending now, for a value
/// per query kind.
fn range_body(minutes: i64, value: &str) -> Value {
    let now = Utc::now().timestamp() / 60 * 60;
    let values: Vec<Value> = (0..minutes)
        .map(|i| json!([now - 60 * (minutes - i), value]))
        .collect();
    json!({"status":"success","data":{"resultType":"matrix","result":[{"metric":{},"values":values}]}})
}

fn query_of(req: &Request) -> String {
    req.url
        .query_pairs()
        .find(|(k, _)| k == "query")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

#[tokio::test]
async fn the_command_reports_a_regression_sends_the_event_and_exits_zero() {
    let api = MockServer::start().await;
    let ingress = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .and(header("authorization", "Bearer query-key-value"))
        .respond_with(|req: &Request| {
            let q = query_of(req);
            let new = q.contains("service_version=\"13\"");
            let body = if q.starts_with("histogram_quantile") {
                range_body(30, "290")
            } else if q.contains("STATUS_CODE_ERROR") {
                // Regression: 24 of 120 requests fail on the new version.
                if new {
                    range_body(14, "24")
                } else {
                    range_body(30, "0")
                }
            } else {
                range_body(30, "120")
            };
            ResponseTemplate::new(200).set_body_json(body)
        })
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .and(header("authorization", "Bearer send-key-value"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"ev-1"})))
        .expect(1)
        .mount(&ingress)
        .await;

    let dir = tempdir();
    let summary = dir.path().join("summary.md");
    let out = gate_cmd(
        &api.uri(),
        &ingress.uri(),
        dir.path(),
        &summary.display().to_string(),
    )
    .assert()
    .success();
    let stdout: Value = serde_json::from_slice(&out.get_output().stdout).expect("json stdout");
    assert_eq!(stdout["result"], "fail");
    assert_eq!(stdout["dryRun"], true);
    assert_eq!(stdout["eventId"], "ev-1");
    let md = std::fs::read_to_string(&summary).expect("summary written");
    assert!(md.contains("Olly would have blocked: error rate"), "{md}");

    let sent = &ingress.received_requests().await.expect("requests")[0];
    let body: Value = serde_json::from_slice(&sent.body).expect("event json");
    assert_eq!(
        body["opsEvent"]["attributes"]["additional"]["gate"]["result"],
        "fail"
    );
    assert_eq!(
        body["opsEvent"]["attributes"]["additional"]["gate"]["dryRun"],
        true
    );
    let stderr = String::from_utf8_lossy(&out.get_output().stderr);
    assert!(!stderr.contains("query-key-value") && !stderr.contains("send-key-value"));
}

#[tokio::test]
async fn the_command_is_inconclusive_and_exits_zero_when_the_api_is_down() {
    let api = MockServer::start().await;
    let ingress = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503).set_body_string("upstream down"))
        .mount(&api)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"ev-2"})))
        .expect(1)
        .mount(&ingress)
        .await;
    let dir = tempdir();
    let summary = dir.path().join("summary.md");
    let out = gate_cmd(
        &api.uri(),
        &ingress.uri(),
        dir.path(),
        &summary.display().to_string(),
    )
    .assert()
    .success();
    let stdout: Value = serde_json::from_slice(&out.get_output().stdout).expect("json");
    assert_eq!(stdout["result"], "inconclusive");
    let md = std::fs::read_to_string(&summary).expect("summary");
    assert!(
        md.contains("Olly could not check: the Coralogix query API failed"),
        "{md}"
    );
    let sent = &ingress.received_requests().await.expect("requests")[0];
    let body: Value = serde_json::from_slice(&sent.body).expect("event json");
    assert_eq!(
        body["opsEvent"]["attributes"]["additional"]["gate"]["result"],
        "inconclusive"
    );
}

#[tokio::test]
async fn an_unreachable_api_and_ingress_still_exit_zero() {
    let dir = tempdir();
    let summary = dir.path().join("summary.md");
    // Port 9 (discard) on loopback: connection refused.
    let out = gate_cmd(
        "http://127.0.0.1:9",
        "http://127.0.0.1:9",
        dir.path(),
        &summary.display().to_string(),
    )
    .assert()
    .success();
    let stdout: Value = serde_json::from_slice(&out.get_output().stdout).expect("json");
    assert_eq!(stdout["result"], "inconclusive");
    assert_eq!(stdout["eventId"], Value::Null);
    let stderr = String::from_utf8_lossy(&out.get_output().stderr);
    assert!(stderr.contains("gate event not sent"), "{stderr}");
}

#[test]
fn the_gate_needs_dry_run_in_slice_0() {
    let dir = tempdir();
    Command::cargo_bin("cx")
        .expect("binary")
        .env("CX_HOME", dir.path())
        .args([
            "deployments",
            "gate",
            "--service",
            "s",
            "--environment",
            "e",
        ])
        .assert()
        .failure();
}

#[test]
fn the_command_judges_a_fixture_input_offline() {
    let case = case("regression");
    let dir = tempdir();
    let input = write(dir.path(), "input.json", &case["input"].to_string());
    let out = Command::cargo_bin("cx")
        .expect("binary")
        .env("CX_HOME", dir.path())
        .env_remove("GITHUB_STEP_SUMMARY")
        .args([
            "deployments",
            "gate",
            "--dry-run",
            "--service",
            "s",
            "--environment",
            "e",
            "--input",
            &input,
            "-o",
            "json",
        ])
        .assert()
        .success();
    let stdout: Value = serde_json::from_slice(&out.get_output().stdout).expect("json");
    assert_eq!(stdout["result"], case["expected"]["overall"]);
    assert_eq!(
        stdout["checks"][0]["result"],
        case["expected"]["metrics"]["errorRate"]
    );
}

// ── --deadline (SLO-G1, stability risk R3) ──────────────────────────

/// Mounts range responses that read as a regression on the new version.
async fn mount_regression(api: &MockServer, delay: std::time::Duration) {
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(move |req: &Request| {
            let q = query_of(req);
            let new = q.contains("service_version=\"13\"");
            let body = if q.starts_with("histogram_quantile") {
                range_body(30, "290")
            } else if q.contains("STATUS_CODE_ERROR") {
                if new {
                    range_body(14, "24")
                } else {
                    range_body(30, "0")
                }
            } else {
                range_body(30, "120")
            };
            ResponseTemplate::new(200)
                .set_body_json(body)
                .set_delay(delay)
        })
        .mount(api)
        .await;
}

#[tokio::test]
async fn a_backend_slower_than_the_deadline_is_inconclusive_within_the_deadline() {
    let api = MockServer::start().await;
    let ingress = MockServer::start().await;
    // Each query takes longer than the whole deadline.
    mount_regression(&api, std::time::Duration::from_secs(20)).await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"ev-3"})))
        .expect(1)
        .mount(&ingress)
        .await;
    let dir = tempdir();
    let summary = dir.path().join("summary.md");
    let started = std::time::Instant::now();
    let out = gate_cmd(
        &api.uri(),
        &ingress.uri(),
        dir.path(),
        &summary.display().to_string(),
    )
    .args(["--deadline", "2s"])
    .timeout(std::time::Duration::from_secs(30))
    .assert()
    .success();
    // Deadline 2 s plus a margin for process start on a loaded CI runner,
    // far below one 20 s query (four queries without the deadline).
    let elapsed = started.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "took {elapsed:?}, deadline 2s"
    );
    let stdout: Value = serde_json::from_slice(&out.get_output().stdout).expect("json");
    assert_eq!(stdout["result"], "inconclusive");
    let line = stdout["summary"].as_str().expect("summary");
    assert!(line.contains("deadline reached"), "{line}");
    assert!(
        !line.contains("would pass") && !line.contains("blocked"),
        "{line}"
    );
    let md = std::fs::read_to_string(&summary).expect("summary");
    assert!(md.contains("deadline reached"), "{md}");

    let sent = &ingress.received_requests().await.expect("requests")[0];
    let body: Value = serde_json::from_slice(&sent.body).expect("event json");
    let gate = &body["opsEvent"]["attributes"]["additional"]["gate"];
    assert_eq!(gate["result"], "inconclusive");
    assert_eq!(gate["outcome"], "inconclusive");
    assert!(
        gate["reason"]
            .as_str()
            .expect("reason")
            .contains("deadline reached"),
        "{gate}"
    );
    assert_eq!(gate["checks"], json!({}));
}

#[tokio::test]
async fn a_fast_backend_is_not_affected_by_the_deadline() {
    let api = MockServer::start().await;
    let ingress = MockServer::start().await;
    mount_regression(&api, std::time::Duration::ZERO).await;
    Mock::given(method("POST"))
        .and(path("/v1/ops-events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"ev-4"})))
        .expect(1)
        .mount(&ingress)
        .await;
    let dir = tempdir();
    let summary = dir.path().join("summary.md");
    let out = gate_cmd(
        &api.uri(),
        &ingress.uri(),
        dir.path(),
        &summary.display().to_string(),
    )
    .args(["--deadline", "30s"])
    .assert()
    .success();
    let stdout: Value = serde_json::from_slice(&out.get_output().stdout).expect("json");
    assert_eq!(stdout["result"], "fail");
    assert_eq!(stdout["eventId"], "ev-4");
    assert!(!stdout["summary"]
        .as_str()
        .unwrap_or_default()
        .contains("deadline"));
}

#[test]
fn the_deadline_flag_defaults_to_120s_and_takes_a_duration() {
    let dir = tempdir();
    let help = Command::cargo_bin("cx")
        .expect("binary")
        .env("CX_HOME", dir.path())
        .args(["deployments", "gate", "--help"])
        .assert()
        .success();
    let text = String::from_utf8_lossy(&help.get_output().stdout).into_owned();
    assert!(text.contains("--deadline <DEADLINE>"), "{text}");
    assert!(text.contains("[default: 120s]"), "{text}");

    Command::cargo_bin("cx")
        .expect("binary")
        .env("CX_HOME", dir.path())
        .args([
            "deployments",
            "gate",
            "--dry-run",
            "--service",
            "s",
            "--environment",
            "e",
            "--deadline",
            "soon",
        ])
        .assert()
        .failure();
}
