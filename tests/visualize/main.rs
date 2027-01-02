#[path = "../common/mod.rs"]
mod common;

use chrono::{TimeZone, Utc};
use serde_json::Value;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use std::sync::Arc;

use coralogix_cli::commands::visualize::draw::{draw, DrawOpts};
use coralogix_cli::commands::visualize::link::LinkMode;
use coralogix_cli::commands::visualize::range::{self, TimeRange};
use coralogix_cli::commands::visualize::style::ColorLevel;
use coralogix_cli::commands::visualize::view::View;
use coralogix_cli::commands::visualize::{alert, dashboard, entry, logs, saved_view, spans, trace};
use coralogix_cli::config::{AuthKind, ResolvedConfig};
use coralogix_cli::execution::ExecutionTarget;

const START: &str = "2026-12-16T09:00:00Z";
const END: &str = "2026-12-16T10:00:00Z";

fn test_range() -> TimeRange {
    let now = Utc.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap();
    range::resolve(START, END, now).unwrap()
}

fn ndjson(rows: &[String]) -> String {
    let mut lines = vec![r#"{"queryId":{"queryId":"q"}}"#.to_string()];
    if !rows.is_empty() {
        lines.push(format!(
            r#"{{"result":{{"results":[{}]}}}}"#,
            rows.join(",")
        ));
    }
    lines.push(r#"{"statistics":{"status":"COMPLETED"}}"#.to_string());
    lines.join("\n")
}

fn agg_row(user_data: Value) -> String {
    serde_json::json!({"metadata": [], "labels": [], "userData": user_data.to_string()}).to_string()
}

fn log_row(severity: &str, ts: &str, subsystem: &str, message: &str) -> String {
    serde_json::json!({
        "metadata": [{"key": "severity", "value": severity}, {"key": "timestamp", "value": ts}],
        "labels": [{"key": "subsystemname", "value": subsystem}],
        "userData": serde_json::json!({"message": message}).to_string(),
    })
    .to_string()
}

async fn mount(server: &MockServer, histogram: Vec<String>, rows: Vec<String>) {
    mount_bodies(server, ndjson(&histogram), ndjson(&rows)).await;
}

async fn mount_bodies(server: &MockServer, histogram: String, rows: String) {
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .and(body_string_contains("groupby roundTime"))
        .respond_with(ResponseTemplate::new(200).set_body_string(histogram))
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(ResponseTemplate::new(200).set_body_string(rows))
        .mount(server)
        .await;
}

fn target_with_console(base_url: &str) -> Arc<ExecutionTarget> {
    // test_target installs the rustls provider.
    let _ = common::test_target("init", base_url);
    let cfg = ResolvedConfig {
        profile_name: "a".into(),
        api_key: "test-api-key-00000".into(),
        auth_kind: AuthKind::ApiKey,
        endpoint: base_url.into(),
        default_tier: coralogix_cli::Tier::Archive,
        console_url: Some("https://team.example.com".into()),
        credentials_overridden: false,
    };
    Arc::new(ExecutionTarget::new(cfg).unwrap())
}

fn plain(width: u16) -> DrawOpts {
    DrawOpts {
        width,
        color: ColorLevel::None,
        link: LinkMode::Plain,
    }
}

async fn logs_server() -> MockServer {
    let server = MockServer::start().await;
    mount(
        &server,
        vec![
            agg_row(serde_json::json!({"t": "2026-12-16T09:10:00Z", "s": "Error", "n": 3})),
            agg_row(serde_json::json!({"t": "2026-12-16T09:10:00Z", "s": 3, "n": 5})),
            agg_row(serde_json::json!({"t": "2026-12-16T09:20:00Z", "s": "WARNING", "n": 2})),
        ],
        vec![
            log_row(
                "5",
                "2026-12-16T09:59:01.123Z",
                "checkout",
                "payment failed",
            ),
            log_row("Warning", "2026-12-16T09:58:00Z", "cart", "slow"),
        ],
    )
    .await;
    server
}

async fn dataprime_calls(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/dataprime/query")
        .count()
}

fn to_json(view: &View) -> Value {
    serde_json::to_value(view).unwrap()
}

#[tokio::test]
async fn logs_text_draws_histogram_and_rows() {
    let server = logs_server().await;
    let t = target_with_console(&server.uri());
    let view = logs::build(
        &t,
        "filter $m.severity >= WARNING",
        None,
        &test_range(),
        false,
    )
    .await
    .unwrap();
    let out = draw(&view, &plain(100));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "Logs · 09:00 → 10:00 UTC (custom)", "{out}");
    assert_eq!(
        lines[1],
        "DataPrime  source logs | filter $m.severity >= WARNING"
    );
    assert!(out.contains("Logs over time by severity"), "{out}");
    assert!(out.contains("Latest logs"), "{out}");
    assert!(out.contains("payment failed"), "{out}");
    assert!(out.contains("10 matches"), "{out}");
    assert_eq!(
        *lines.last().unwrap(),
        "https://team.example.com/explore?query=source+logs+%7C+filter+%24m.severity+%3E%3D+WARNING\
         &queryType=dataprime&datasets=default%2Flogs&from=1797411600000&to=1797415200000&page=logs"
    );
    assert_eq!(dataprime_calls(&server).await, 2);

    let targets = vec![t];
    for _ in 0..1 {
        entry::logs(
            &targets,
            "filter $m.severity >= WARNING",
            None,
            "now-1h",
            "now",
            &entry::VisualizeFlags::default(),
        )
        .await
        .expect("text run should succeed");
    }
}

#[tokio::test]
async fn logs_query_with_source_keeps_one_source() {
    let server = logs_server().await;
    let t = target_with_console(&server.uri());
    let q = "source logs | filter $m.severity >= WARNING";
    let view = logs::build(&t, q, None, &test_range(), false)
        .await
        .unwrap();
    assert_eq!(view.query.as_ref().unwrap().text, q);
    assert_eq!(view.url.as_deref().unwrap().matches("source").count(), 1);
}

#[tokio::test]
async fn logs_warnings_show_once_in_text_and_in_json() {
    let server = MockServer::start().await;
    let warning =
        r#"{"warning":{"compileWarning":{"warningMessage":"keypath does not exist: $d.foo"}}}"#;
    let with_warning = |rows: &[String]| format!("{}\n{warning}", ndjson(rows));
    mount_bodies(
        &server,
        with_warning(&[agg_row(
            serde_json::json!({"t": "2026-12-16T09:10:00Z", "s": "Error", "n": 1}),
        )]),
        with_warning(&[log_row("5", "2026-12-16T09:10:01Z", "cart", "x")]),
    )
    .await;
    let t = common::test_target("a", &server.uri());
    let view = logs::build(&t, "filter $d.foo == 1", None, &test_range(), false)
        .await
        .unwrap();
    assert_eq!(view.warnings.len(), 1);
    let out = draw(&view, &plain(100));
    assert_eq!(out.matches("query warning").count(), 1, "{out}");
    assert!(out.contains("query warning:"));
    assert!(
        out.contains("query warning: keypath does not exist: $d.foo"),
        "{out}"
    );
    let json = to_json(&view);
    assert_eq!(
        json["warnings"][0]["compileWarning"]["warningMessage"],
        "keypath does not exist: $d.foo"
    );
}

#[tokio::test]
async fn logs_json_returns_view() {
    let server = logs_server().await;
    let t = common::test_target("a", &server.uri());
    let view = logs::build(
        &t,
        "filter $m.severity >= WARNING",
        None,
        &test_range(),
        false,
    )
    .await
    .unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Logs");
    assert_eq!(v["widgets"][0]["type"], "histogram");
    assert_eq!(v["widgets"][1]["type"], "table");
    assert!(v["query"]["text"]
        .as_str()
        .unwrap()
        .starts_with("source logs |"));
    let series: Vec<&str> = v["widgets"][0]["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s[0].as_str().unwrap())
        .collect();
    assert_eq!(series, ["Info", "Warning", "Error"]);
    assert_eq!(v["footer"][0], "10 matches");
    let rows = v["widgets"][1]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0]["text"], "09:59:01");
    assert_eq!(rows[0][1]["text"], "Error");
    assert_eq!(rows[0][1]["tone"], "error");
    assert_eq!(rows[0][2]["text"], "checkout");
    assert_eq!(rows[0][3]["text"], "payment failed");
    assert_eq!(v["widgets"][1]["total"], 2);
    let bodies: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect();
    assert!(bodies
        .iter()
        .any(|b| b.contains("filter $m.severity >= WARNING | orderby $m.timestamp desc")));
}

#[tokio::test]
async fn logs_aggregation_uses_auto_chart() {
    let server = MockServer::start().await;
    mount(
        &server,
        vec![],
        vec![
            agg_row(serde_json::json!({"sub": "checkout", "n": 7})),
            agg_row(serde_json::json!({"sub": "cart", "n": 2})),
        ],
    )
    .await;
    let t = common::test_target("a", &server.uri());
    let q = "groupby $l.subsystemname as sub aggregate count() as n";
    let view = logs::build(&t, q, None, &test_range(), false)
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"].as_array().unwrap().len(), 1);
    assert_eq!(v["widgets"][0]["type"], "bars");
    assert_eq!(dataprime_calls(&server).await, 1);
}

#[tokio::test]
async fn logs_empty_result_draws_placeholders() {
    let server = MockServer::start().await;
    mount(&server, vec![], vec![]).await;
    let t = common::test_target("a", &server.uri());
    let view = logs::build(&t, "filter true", None, &test_range(), false)
        .await
        .unwrap();
    let v = to_json(&view);
    assert!(v["footer"].as_array().unwrap().is_empty());
    assert!(v.get("warnings").is_none());
    for (i, title) in ["Logs over time by severity", "Latest logs"]
        .iter()
        .enumerate()
    {
        assert_eq!(v["widgets"][i]["type"], "placeholder");
        assert_eq!(v["widgets"][i]["title"], *title);
        assert_eq!(v["widgets"][i]["reason"], "No data in this time range.");
    }
    let targets = vec![t];
    entry::logs(
        &targets,
        "filter true",
        None,
        "now-1h",
        "now",
        &entry::VisualizeFlags::default(),
    )
    .await
    .expect("empty result is not an error");
}

#[tokio::test]
async fn one_failing_profile_does_not_stop_others() {
    let ok = logs_server().await;
    let bad = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
        .mount(&bad)
        .await;
    let targets = vec![
        common::test_target("a", &ok.uri()),
        common::test_target("b", &bad.uri()),
    ];
    let err = entry::logs(
        &targets,
        "filter true",
        None,
        "now-1h",
        "now",
        &entry::VisualizeFlags::default(),
    )
    .await
    .expect_err("a failed profile makes the command fail");
    assert_eq!(err.to_string(), "profiles failed: b");
    assert_eq!(dataprime_calls(&ok).await, 2);
}

#[tokio::test]
async fn single_failing_profile_returns_its_error() {
    let bad = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
        .mount(&bad)
        .await;
    let targets = vec![common::test_target("b", &bad.uri())];
    let err = entry::logs(
        &targets,
        "filter true",
        None,
        "now-1h",
        "now",
        &entry::VisualizeFlags::default(),
    )
    .await
    .expect_err("the only profile failed");
    assert!(err.to_string().contains("boom"), "{err:#}");
    assert!(!format!("{err:#}").contains("profile 'b'"), "{err:#}");
    let err = entry::spans(
        &targets,
        None,
        Some("408774"),
        None,
        "now-1h",
        "now",
        &entry::VisualizeFlags::default(),
    )
    .await
    .expect_err("short prefix");
    assert_eq!(
        format!("{err:#}"),
        "use at least 8 characters of the trace ID"
    );
}

fn span_row(trace: &str, ts_ms: i64) -> String {
    serde_json::json!({
        "metadata": [{"key": "timestampMillis", "value": ts_ms.to_string()}],
        "labels": [{"key": "serviceName", "value": "cart"}, {"key": "operationName", "value": "GET /cart"}],
        "userData": serde_json::json!({
            "traceID": trace, "duration": 59850,
            "process": {"tags": {"telemetry.sdk.name": "opentelemetry"}},
            "tags": {"span.kind": "server", "http.status_code": "500"}
        }).to_string(),
    })
    .to_string()
}

fn trace_span_row(
    trace: &str,
    id: &str,
    parent: Option<&str>,
    start_us: u64,
    dur_us: u64,
    service: &str,
    error: bool,
) -> String {
    let refs = parent.map_or(
        serde_json::json!([]),
        |p| serde_json::json!([{"spanID": p}]),
    );
    serde_json::json!({
        "metadata": [{"key": "timestamp", "value": (start_us * 1000).to_string()}],
        "labels": [{"key": "serviceName", "value": service}],
        "userData": serde_json::json!({
            "traceID": trace, "spanID": id, "references": refs, "startTime": start_us, "duration": dur_us,
            "operationName": format!("op-{id}"), "process": {"serviceName": service},
            "tags": {"error": if error { "true" } else { "false" }},
        }).to_string(),
    })
    .to_string()
}

#[tokio::test]
async fn spans_table_json_text_and_resource_column_width() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&[
            span_row("aaaa1111bbbb2222", 1797415100000),
            span_row("cccc3333dddd4444", 1797415000000),
        ])))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = spans::build(
        &t,
        "filter $l.serviceName == 'cart'",
        None,
        &test_range(),
        false,
    )
    .await
    .unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Spans");
    assert_eq!(v["widgets"][0]["type"], "table");
    let row = &v["widgets"][0]["rows"][0];
    assert_eq!(row[0]["text"], "aaaa1111bbbb");
    assert_eq!(row[4]["text"], "Server ←");
    assert_eq!(row[5]["text"], "59.85ms");
    assert_eq!(row[6]["tone"], "error");
    assert_eq!(
        v["footer"][1],
        "Waterfall of a trace  cx spans --trace aaaa1111bbbb -o visualize"
    );
    assert!(v["url"]
        .as_str()
        .unwrap()
        .contains("datasets=default%2Fspans"));
    let body =
        String::from_utf8_lossy(&server.received_requests().await.unwrap()[0].body).into_owned();
    assert!(body.contains("orderby $m.timestamp desc"), "{body}");

    let narrow = draw(&view, &plain(78));
    let wide = draw(&view, &plain(120));
    assert!(
        narrow.contains("Trace ID") && !narrow.contains("Resource"),
        "{narrow}"
    );
    assert!(
        wide.contains("Resource") && wide.contains("opentelemetry"),
        "{wide}"
    );
    let q = view.query.as_ref().unwrap();
    assert_eq!(q.text, "source spans | filter $l.serviceName == 'cart'");
}

#[tokio::test]
async fn spans_empty_and_source_kept_and_run_ok() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&[])))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let q = "source spans | filter true";
    let view = spans::build(&t, q, None, &test_range(), false)
        .await
        .unwrap();
    assert_eq!(view.query.as_ref().unwrap().text, q);
    let v = to_json(&view);
    assert_eq!(v["widgets"][0]["type"], "placeholder");
    assert!(v["footer"].as_array().unwrap().is_empty());
    entry::spans(
        &[t],
        Some("filter true"),
        None,
        None,
        "now-1h",
        "now",
        &entry::VisualizeFlags::default(),
    )
    .await
    .expect("empty result is not an error");
}

async fn spans_view(user_data: Value) -> View {
    let row = serde_json::json!({
        "metadata": [{"key": "timestampMillis", "value": "1797415100000"}],
        "labels": [{"key": "serviceName", "value": "cart"}, {"key": "operationName", "value": "GET"}],
        "userData": user_data.to_string(),
    })
    .to_string();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&[row])))
        .mount(&server)
        .await;
    let t = common::test_target("a", &server.uri());
    spans::build(&t, "limit 1", None, &test_range(), false)
        .await
        .unwrap()
}

#[tokio::test]
async fn spans_resource_column_appears_at_width_100_not_99() {
    let view = spans_view(serde_json::json!({
        "traceID": "aaaa1111bbbb2222", "duration": 1000,
        "process": {"tags": {"telemetry.sdk.name": "opentelemetry"}}
    }))
    .await;
    assert!(!draw(&view, &plain(99)).contains("Resource"));
    assert!(draw(&view, &plain(100)).contains("Resource"));
}

#[tokio::test]
async fn spans_row_fits_width_78_without_ellipsis() {
    let view = spans_view(serde_json::json!({
        "traceID": "0123456789abcdef0123", "duration": 999_994,
        "tags": {"span.kind": "client", "otel.status_code": "UNSET"}
    }))
    .await;
    let out = draw(&view, &plain(78));
    for text in ["0123456789ab", "UNSET", "999.99ms", "Client →"] {
        assert!(out.contains(text), "{text} missing in:\n{out}");
    }
    let data_row = out.lines().find(|l| l.contains("0123456789ab")).unwrap();
    assert!(!data_row.contains('…'), "{out}");
    assert!(out.lines().all(|l| l.chars().count() <= 78), "{out}");
}

const TRACE_ID: &str = "204e20e985d14ceb9beb20c68dce643d";

#[tokio::test]
async fn trace_draws_waterfall_and_returns_view() {
    let server = MockServer::start().await;
    let rows = ndjson(&[
        trace_span_row(TRACE_ID, "b", Some("a"), 1_000_500, 2_000, "cart", true),
        trace_span_row(TRACE_ID, "a", None, 1_000_000, 9_730, "frontend", false),
    ]);
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .and(body_string_contains(format!(
            "source spans | filter $d.traceID == '{TRACE_ID}'"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(rows))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = trace::build(&t, TRACE_ID, &test_range()).await.unwrap();
    let out = draw(&view, &plain(100));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0], "Trace 204e20e9… · 09:00 → 10:00 UTC (custom)",
        "{out}"
    );
    assert!(out.contains("op-a") && out.contains("└ op-b"), "{out}");
    assert!(
        out.contains('✕') && out.contains("█ frontend") && out.contains("▓ cart"),
        "{out}"
    );
    assert!(out.contains("9.73ms · 2 spans · 1 error"), "{out}");
    assert_eq!(
        *lines.last().unwrap(),
        format!(
            "https://team.example.com/explore?dataset=spans&from=0&to=1801009\
             &tdd_referrerPageName=Explore&tdd_start=0&tdd_end=1801009730&tdd_traceId={TRACE_ID}\
             &tdd_viewType=gantt&tdd_selectedLogicalLayerServiceType=0&tdd_graphView=1\
             &isTracingSidebarOpened=true"
        ),
        "{out}"
    );

    let v = to_json(&view);
    assert_eq!(v["widgets"][0]["type"], "waterfall");
    assert_eq!(v["widgets"][0]["spans"][0]["name"], "op-a");
    assert_eq!(v["widgets"][0]["spans"][1]["start_us"], 500);
    assert_eq!(v["widgets"][0]["legend"][0][0], "frontend");
    assert_eq!(v["query"]["language"], "data_prime");
}

#[tokio::test]
async fn trace_not_found_is_clear_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&[])))
        .mount(&server)
        .await;
    let t = common::test_target("a", &server.uri());
    let err = trace::build(&t, "abc12345", &test_range())
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "no spans found for trace abc12345 between 2026-12-16T09:00:00Z and 2026-12-16T10:00:00Z; try --start now-24h"
    );
}

#[tokio::test]
async fn trace_rejects_quotes_in_id() {
    let t = common::test_target("a", "http://127.0.0.1:9");
    assert!(trace::build(&t, "x' | source logs", &test_range())
        .await
        .is_err());
}

async fn spans_server(rows: Vec<String>) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .and(body_string_contains(
            "source spans | filter $d.traceID.startsWith('204e20e985d1')",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&rows)))
        .mount(&server)
        .await;
    server
}

const VIEW_PATH: &str = "/mgmt/openapi/5/data-exploration/views/v1/views/v1";

async fn view_server(view: Value) -> MockServer {
    let server = logs_server().await;
    Mock::given(method("GET"))
        .and(path(VIEW_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(view))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn trace_prefix_draws_one_trace() {
    let server = spans_server(vec![trace_span_row(
        TRACE_ID, "a", None, 1, 5, "frontend", false,
    )])
    .await;
    let t = target_with_console(&server.uri());
    let view = trace::build(&t, "204e20e985d1", &test_range())
        .await
        .unwrap();
    assert_eq!(view.title, "Trace 204e20e9…");
    let exact = format!("source spans | filter $d.traceID == '{TRACE_ID}'");
    assert_eq!(view.query.as_ref().unwrap().text, exact);
    assert!(view.url.as_deref().unwrap().contains(TRACE_ID));
}

#[tokio::test]
async fn trace_prefix_with_two_traces_lists_both() {
    let other = "204e20e985d1ffffffffffffffffffff";
    let server = spans_server(vec![
        trace_span_row(TRACE_ID, "a", None, 1, 5, "frontend", false),
        trace_span_row(other, "b", None, 2, 5, "frontend", false),
        trace_span_row(TRACE_ID, "c", Some("a"), 3, 5, "frontend", false),
    ])
    .await;
    let t = common::test_target("a", &server.uri());
    let err = trace::build(&t, "204e20e985d1", &test_range())
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        format!("prefix 204e20e985d1 matches 2 traces: {TRACE_ID}, {other}; use more characters")
    );
}

#[tokio::test]
async fn trace_short_prefix_is_error() {
    let t = common::test_target("a", "http://127.0.0.1:9");
    let err = trace::build(&t, "204e2", &test_range()).await.unwrap_err();
    assert_eq!(err.to_string(), "use at least 8 characters of the trace ID");
}

#[tokio::test]
async fn metrics_draws_line_and_json_has_link() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {"service": "cart"}, "values": [[1_797_411_600, "1"], [1_797_411_660, "3"]]},
                {"metric": {"service": "pay"}, "values": [[1_797_411_600, "NaN"], [1_797_411_660, "2"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = coralogix_cli::commands::visualize::metrics::build(&t, "up", &test_range(), None)
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"][0]["type"], "line");
    assert_eq!(v["query"]["language"], "promql");
    assert_eq!(v["footer"][0], "step 1m · 2 series");
    assert!(v["url"]
        .as_str()
        .unwrap()
        .starts_with("https://team.example.com/explore/metrics?query=up"));
    let req = &server.received_requests().await.unwrap()[0];
    assert!(req.url.query().unwrap().contains("step=1m"));
    let drawn = draw(&view, &plain(100));
    assert!(drawn.contains("cart") && drawn.contains("pay"), "{drawn}");
}

#[tokio::test]
async fn metrics_uses_the_step_the_user_gives() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {}, "values": [[1_797_411_600, "1"], [1_797_415_200, "3"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let step = Some((3_600_000, "1h".to_string()));
    let view = coralogix_cli::commands::visualize::metrics::build(&t, "up", &test_range(), step)
        .await
        .unwrap();
    assert_eq!(to_json(&view)["footer"][0], "step 1h · 1 series");
    let req = &server.received_requests().await.unwrap()[0];
    assert!(req.url.query().unwrap().contains("step=1h"));
}

fn view_now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 16, 10, 0, 0).unwrap()
}

#[tokio::test]
async fn view_lucene_query_and_quick_range() {
    let server = view_server(serde_json::json!({
        "id": "v1", "name": "Errors",
        "searchQuery": {"query": "error"},
        "timeSelection": {"quickSelection": {"caption": "Last 15 minutes", "seconds": 900}},
        "filters": {"filters": [{"name": "applicationName"}]}
    }))
    .await;
    let t = target_with_console(&server.uri());
    let view = saved_view::build(&t, "v1", None, view_now()).await.unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Errors");
    assert_eq!(v["query"]["language"], "lucene");
    assert_eq!(v["query"]["text"], "error");
    assert_eq!(v["range"]["label"], "last 15m");
    assert_eq!(v["url"], "https://team.example.com/explore?viewId=v1");
    let footer = v["footer"].to_string();
    assert!(footer.contains("saved view · default/logs"), "{footer}");
    assert!(
        footer.contains("Filters of the view are not applied here"),
        "{footer}"
    );
    let bodies: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect();
    assert!(bodies.iter().any(|b| b.contains("lucene 'error'")));
}

#[tokio::test]
async fn cli_range_overrides_view_range() {
    let server = view_server(serde_json::json!({
        "name": "V", "searchQuery": {"query": "source logs | filter true"},
        "timeSelection": {"quickSelection": {"seconds": 900}}
    }))
    .await;
    let t = target_with_console(&server.uri());
    let range = test_range();
    let view = saved_view::build(&t, "v1", Some(&range), view_now())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["range"]["label"], "custom");
    assert_eq!(v["range"]["start"], "2026-12-16T09:00:00Z");
    assert_eq!(v["query"]["language"], "data_prime");
    assert!(!v["footer"].to_string().contains("Filters of the view"));
}

#[tokio::test]
async fn spans_view_uses_the_spans_layout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(VIEW_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "Slow spans", "searchQuery": {"query": "source spans | filter $m.duration > 1"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(ndjson(&[span_row("112291a540c0d345", 1)])),
        )
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = saved_view::build(&t, "v1", Some(&test_range()), view_now())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Slow spans");
    assert_eq!(v["widgets"][0]["type"], "table");
    assert_eq!(v["widgets"][0]["columns"][0]["name"], "Trace ID");
    assert!(v["footer"]
        .to_string()
        .contains("saved view · default/spans"));
    let body =
        String::from_utf8(server.received_requests().await.unwrap()[1].body.clone()).unwrap();
    assert!(body.contains(r#""defaultSource":"spans""#), "{body}");
}

#[tokio::test]
async fn logs_histogram_at_the_row_limit_is_placeholder() {
    let server = MockServer::start().await;
    let rows: Vec<String> = (0..2000)
        .map(|_| agg_row(serde_json::json!({"t": "2026-12-16T09:10:00Z", "s": "Error", "n": 1})))
        .collect();
    mount(&server, rows, vec![]).await;
    let t = target_with_console(&server.uri());
    let view = logs::build(&t, "filter true", None, &test_range(), false)
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(
        v["widgets"][0]["reason"],
        "Too many rows for this range. Use a shorter --start."
    );
    assert!(!v["footer"].to_string().contains("matches"));
}

#[tokio::test]
async fn snake_case_view_json_is_read() {
    let server = view_server(serde_json::json!({
        "name": "Snake", "search_query": {"query": "warn"},
        "time_selection": {"custom_selection": {
            "from_time": "2026-12-16T08:00:00Z", "to_time": "2026-12-16T09:00:00Z"}}
    }))
    .await;
    let t = target_with_console(&server.uri());
    let view = saved_view::build(&t, "v1", None, view_now()).await.unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Snake");
    assert_eq!(v["query"]["text"], "warn");
    assert_eq!(v["range"]["label"], "custom");
    assert_eq!(v["range"]["start"], "2026-12-16T08:00:00Z");
}

#[tokio::test]
async fn spans_wide_terminal_gives_operation_the_room() {
    let view = spans_view(serde_json::json!({
        "traceID": "0123456789abcdef0123", "duration": 1000,
        "tags": {"span.kind": "server", "otel.status_code": "OK"}
    }))
    .await;
    let mut view = view;
    if let coralogix_cli::commands::visualize::view::Widget::Table { rows, .. } =
        &mut view.widgets[0].widget
    {
        rows[0][3].text = "POST /api/checkout/x".into();
    }
    let out = draw(&view, &plain(140));
    assert!(out.contains("POST /api/checkout/x"), "{out}");
    assert!(out.lines().all(|l| l.chars().count() <= 140), "{out}");
}

#[tokio::test]
async fn trace_id_is_lower_cased_before_the_query() {
    let server = spans_server(vec![trace_span_row(
        TRACE_ID, "a", None, 1, 5, "frontend", false,
    )])
    .await;
    let t = common::test_target("a", &server.uri());
    let view = trace::build(&t, "204E20E985D1", &test_range())
        .await
        .unwrap();
    assert_eq!(view.title, "Trace 204e20e9…");
}

#[tokio::test]
async fn case_view_has_card_timeline_and_act_footer() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "case": {
                "id": "uuid-7", "readableId": "CASE-7", "title": "Checkout down",
                "status": "CASE_STATUS_ACTIVE", "priority": "CASE_PRIORITY_P1",
                "createTime": "2026-12-16T09:00:00Z"
            }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-7/events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "events": [
                {"createTime": "2026-12-16T09:10:00Z", "eventData": {"comment": {"unsafeText": "Looking"}}},
                {"createTime": "2026-12-16T09:00:00Z", "eventData": {"statusChanged": {"oldStatus": "CASE_STATUS_ACTIVE", "newStatus": "CASE_STATUS_ACKNOWLEDGED"}}}
            ]
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = coralogix_cli::commands::visualize::case::build(&t, "CASE-7", &test_range())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Case");
    assert_eq!(v["widgets"][0]["title"], "Case CASE-7");
    assert_eq!(v["widgets"][1]["title"], "Timeline");
    assert_eq!(v["url"], "https://team.example.com/cases?id=CASE-7");
    let drawn = draw(&view, &plain(100));
    assert!(
        drawn.contains("Checkout down") && drawn.contains("● Open"),
        "{drawn}"
    );
    let (status, comment) = (
        drawn.find("Status Open → Acknowledged").unwrap(),
        drawn.find("Comment: Looking").unwrap(),
    );
    assert!(status < comment, "oldest first:\n{drawn}");
    assert!(
        drawn.contains(
            "Act  cx cases assign CASE-7 --user <email>   all case actions: cx cases --help"
        ),
        "{drawn}"
    );
}

#[tokio::test]
async fn alert_view_draws_card_and_chart() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/alerts/alerts/v3/al-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "alertDef": {
                "id": "al-1",
                "alertVersionId": "ver-1",
                "lastTriggeredTime": "2026-12-16T09:30:00Z",
                "alertDefProperties": {
                    "name": "Cart errors", "enabled": true,
                    "priority": "ALERT_DEF_PRIORITY_P2",
                    "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
                    "metricThreshold": {
                        "metricFilter": {"promql": "sum(up)"},
                        "rules": [{"condition": {"threshold": 3}}]
                    }
                }
            }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {}, "values": [[1_797_411_600, "1"], [1_797_411_660, "5"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = alert::build(&t, "al-1", &test_range()).await.unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"][0]["type"], "card");
    assert_eq!(v["widgets"][1]["type"], "line");
    assert_eq!(v["widgets"][1]["series"][1]["dashed"], true);
    assert_eq!(v["widgets"].as_array().unwrap().len(), 2);
    assert_eq!(v["footer"], serde_json::json!([]));
    assert_eq!(v["query"]["language"], "promql");
    assert_eq!(v["url"], "https://team.example.com/alerts/al-1");
    let drawn = draw(&view, &plain(100));
    assert!(drawn.contains("threshold 3"), "{drawn}");
    assert!(
        drawn.contains("● Triggered  P2  type: metric threshold"),
        "{drawn}"
    );
    assert!(!drawn.contains("Incidents"), "{drawn}");
}

#[tokio::test]
async fn alert_logs_chart_counts_per_alert_window() {
    let server = MockServer::start().await;
    mount(&server, vec![], vec![]).await;
    let t = target_with_console(&server.uri());
    let def = serde_json::json!({
        "id": "al-2",
        "alertDefProperties": {
            "type": "ALERT_DEF_TYPE_LOGS_THRESHOLD",
            "logsThreshold": {
                "logsFilter": {"simpleFilter": {"luceneQuery": "a\\:b"}},
                "rules": [{"condition": {
                    "threshold": 200000,
                    "timeWindow": {"logsTimeWindowSpecificValue": "LOGS_TIME_WINDOW_VALUE_MINUTES_10"},
                    "conditionType": "LOGS_THRESHOLD_CONDITION_TYPE_MORE_THAN_OR_UNSPECIFIED"
                }}]
            }
        }
    });
    let item = alert::chart_widget(&t, &def, &test_range()).await.unwrap();
    let v = serde_json::to_value(&item).unwrap();
    assert_eq!(v["type"], "line");
    assert_eq!(v["series"][0]["name"], "count per 10m");
    // The shown query is the query that ran, with the count per window.
    assert_eq!(v["query"]["language"], "data_prime");
    assert_eq!(
        v["query"]["text"],
        r"source logs | lucene 'a\\:b' | groupby roundTime($m.timestamp, 10m) as t aggregate count() as n"
    );
    let body =
        String::from_utf8(server.received_requests().await.unwrap()[0].body.clone()).unwrap();
    assert!(body.contains("roundTime($m.timestamp, 10m)"), "{body}");
    assert!(body.contains(r"lucene 'a\\\\:b'"), "{body}");
}

#[tokio::test]
async fn alert_metric_single_point_is_stat() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {}, "values": [[1_797_411_600, "12"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let def = serde_json::json!({"alertDefProperties": {
        "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
        "metricThreshold": {"metricFilter": {"promql": "up"}, "rules": [{"condition": {"threshold": 3}}]}
    }});
    let item = alert::chart_widget(&t, &def, &test_range()).await.unwrap();
    assert_eq!(serde_json::to_value(&item).unwrap()["type"], "stat");
}

async fn dashboard_server() -> MockServer {
    let server = MockServer::start().await;
    let dash = serde_json::json!({"dashboard": {"name": "Shop ", "layout": {"sections": [
        {"options": {"custom": {"name": "Traffic"}}, "rows": [{"widgets": [
            {"title": "Up", "definition": {"gauge": {"query": {"metrics": {"promqlQuery": {"value": "count(up)"}}}}}},
            {"title": "Broken", "definition": {"lineChart": {"queryDefinitions": [
                {"query": {"metrics": {"promqlQuery": {"value": "bad("}}}}
            ]}}},
            {"title": "Notes", "definition": {"markdown": {"markdownText": "x"}}}
        ]}]},
        {"options": {"custom": {"name": "Docs"}}, "rows": [{"widgets": [
            {"title": "Map", "definition": {"hexagon": {}}}
        ]}]}
    ]}}});
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/dashboards/dashboards/v1/d1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(dash))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "vector", "result": [{"metric": {}, "value": [1_797_415_200, "42"]}]}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(500).set_body_string("parse error"))
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn dashboard_failed_query_becomes_placeholder() {
    let server = dashboard_server().await;
    let t = target_with_console(&server.uri());
    let view = dashboard::build(&t, "d1", None, Some(&test_range()), Utc::now())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["title"], "Shop");
    assert_eq!(v["subtitle"], "3 widgets");
    assert_eq!(v["url"], "https://team.example.com/dashboards/d1");
    let w = &v["widgets"];
    assert_eq!(w[0]["type"], "section");
    assert_eq!(w[1]["type"], "stat");
    assert_eq!(w[1]["value"], "42");
    assert_eq!(w[1]["query"]["text"], "count(up)");
    assert_eq!(w[2]["type"], "placeholder");
    assert!(w[2]["reason"]
        .as_str()
        .unwrap()
        .starts_with("query failed: "));
    // Markdown draws as a card; widgets cx cannot draw and an empty section are not shown.
    assert_eq!(w[3]["type"], "card");
    assert_eq!(w[3]["lines"][0][0]["text"], "x");
    assert_eq!(w.as_array().unwrap().len(), 4);
    assert!(!v.to_string().contains("Docs"));
    assert_eq!(
        v["footer"],
        serde_json::json!(["Some widgets cannot be drawn in the terminal. Open the dashboard in Coralogix to see them."])
    );
    let text = draw(&view, &plain(100));
    assert!(text.contains("Up") && text.contains("42"));
    assert!(text.contains("query failed"));
}

#[tokio::test]
async fn dashboard_widget_filter_draws_one() {
    let server = dashboard_server().await;
    let t = target_with_console(&server.uri());
    let view = dashboard::build(&t, "d1", Some("up"), Some(&test_range()), Utc::now())
        .await
        .unwrap();
    assert_eq!(view.subtitle.as_deref(), Some("1 widget"));
    let err = dashboard::build(&t, "d1", Some("nope"), Some(&test_range()), Utc::now())
        .await
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "no widget named \"nope\"; widgets: Up, Broken, Notes, Map"
    );
}

#[tokio::test]
async fn dashboard_filter_with_values_hides_the_widget() {
    let server = MockServer::start().await;
    let dash = serde_json::json!({"dashboard": {"name": "F",
    "filters": [{"enabled": true, "source": {"metrics": {"label": "ns",
        "operator": {"equals": {"selection": {"list": {"values": ["prod"]}}}}}}}],
    "layout": {"sections": [{"rows": [{"widgets": [
        {"title": "Up", "definition": {"gauge": {"query": {"metrics": {"promqlQuery": {"value": "count(up)"}}}}}}
    ]}]}]}}});
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/dashboards/dashboards/v1/f1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(dash))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = dashboard::build(&t, "f1", None, Some(&test_range()), Utc::now())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"], serde_json::json!([]));
    assert!(v["footer"][0]
        .as_str()
        .unwrap()
        .starts_with("Some widgets cannot"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn dashboard_bars_say_how_many_groups_are_not_drawn() {
    let server = MockServer::start().await;
    let dash = serde_json::json!({"dashboard": {"name": "B", "layout": {"sections": [{"rows": [{"widgets": [
        {"title": "By svc", "definition": {"barChart": {"query": {"metrics": {
            "promqlQuery": {"value": "sum by (svc) (up)"}}}}}}
    ]}]}]}}});
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/dashboards/dashboards/v1/b1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(dash))
        .mount(&server)
        .await;
    let result: Vec<_> = (0..25)
        .map(|i| serde_json::json!({"metric": {"svc": format!("s{i}")}, "value": [1_797_415_200, (100 - i).to_string()]}))
        .collect();
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success", "data": {"resultType": "vector", "result": result}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = dashboard::build(&t, "b1", None, Some(&test_range()), Utc::now())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"][0]["items"].as_array().unwrap().len(), 20);
    assert!(v.to_string().contains("+5 groups not drawn"), "{v}");
}

#[tokio::test]
async fn dashboard_too_many_rows_is_placeholder() {
    let server = MockServer::start().await;
    let dash = serde_json::json!({"dashboard": {"name": "T", "layout": {"sections": [{"rows": [{"widgets": [
        {"title": "By sub", "definition": {"barChart": {"query": {"dataprime": {"dataprimeQuery": {
            "text": "source logs | countby $l.subsystemname"}}}}}}
    ]}]}]}}});
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/dashboards/dashboards/v1/t1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(dash))
        .mount(&server)
        .await;
    let body = format!(
        "{}\n{}",
        ndjson(&[agg_row(
            serde_json::json!({"subsystemname": "a", "_count": 1})
        )]),
        r#"{"warning":{"numberOfResultsLimitWarning":{"numberOfResultsLimit":2000}}}"#
    );
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = dashboard::build(&t, "t1", None, Some(&test_range()), Utc::now())
        .await
        .unwrap();
    let w = &to_json(&view)["widgets"][0];
    assert_eq!(w["title"], "By sub");
    assert_eq!(
        w["reason"],
        "Too many rows for this range. Use a shorter --start."
    );
}

async fn mount_case(server: &MockServer, deep_links: Option<Value>) {
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-8"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "case": {"readableId": "CASE-8", "title": "Slow", "createTime": "2026-12-16T09:00:00Z"}
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-8/events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"events": []})))
        .mount(server)
        .await;
    if let Some(body) = deep_links {
        Mock::given(method("GET"))
            .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-8/deep-links"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn case_with_alert_draws_chart() {
    let server = MockServer::start().await;
    mount_case(
        &server,
        Some(serde_json::json!({"deepLinks": {"alertIndicators": {"i1": {
            "alertDef": "https://team.example.com/#/alerts/drilldown/al-9"
        }}}})),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/alerts/alerts/v3/al-9"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "alertDef": {"id": "al-9", "alertDefProperties": {
                "name": "Cart errors",
                "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
                "metricThreshold": {"metricFilter": {"promql": "sum(up)"}, "rules": [{"condition": {"threshold": 3}}]}
            }}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {}, "values": [[1_797_411_600, "1"], [1_797_411_660, "5"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = coralogix_cli::commands::visualize::case::build(&t, "CASE-8", &test_range())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"][2]["title"], "Alert · Cart errors");
    assert_ne!(v["widgets"][2]["type"], "placeholder");
    assert!(!v["footer"][0].as_str().unwrap().contains("No linked"));
    // The header names the case window that the chart covers, not --start.
    assert_eq!(v["range"]["label"], "case window");
    assert_eq!(v["range"]["start"], "2026-12-16T08:30:00Z");
}

#[tokio::test]
async fn case_alert_that_fails_is_a_placeholder() {
    let server = MockServer::start().await;
    mount_case(
        &server,
        Some(serde_json::json!({"deepLinks": {"alertIndicators": {"i1": {
            "alertDef": "https://team.example.com/#/alerts/drilldown/al-9"
        }}}})),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/alerts/alerts/v3/al-9"))
        .respond_with(ResponseTemplate::new(500).set_body_string("boom\nmore"))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = coralogix_cli::commands::visualize::case::build(&t, "CASE-8", &test_range())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"][2]["type"], "placeholder");
    assert_eq!(v["widgets"][2]["title"], "Alert · al-9");
    let reason = v["widgets"][2]["reason"].as_str().unwrap();
    assert!(reason.starts_with("query failed: "), "{reason}");
    assert!(!reason.contains('\n'), "{reason}");
}

#[tokio::test]
async fn case_without_alert_has_footer() {
    let server = MockServer::start().await;
    mount_case(
        &server,
        Some(serde_json::json!({"deepLinks": {"alertIndicators": {}}})),
    )
    .await;
    let t = target_with_console(&server.uri());
    let view = coralogix_cli::commands::visualize::case::build(&t, "CASE-8", &test_range())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"].as_array().unwrap().len(), 2);
    assert_eq!(v["footer"][0], "No linked alert chart");
}

#[tokio::test]
async fn alert_id_is_encoded_in_the_path() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/alerts/alerts/v3/al%231"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "alertDef": {"id": "al#1", "alertDefProperties": {"name": "x", "type": "ALERT_DEF_TYPE_FLOW"}}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    assert!(alert::fetch_def(&t, "al#1").await.is_ok());
}

#[tokio::test]
async fn alert_view_falls_back_to_version_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/alerts/alerts/v3/ver-1"))
        .respond_with(ResponseTemplate::new(404).set_body_string("not found"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/alerts/alerts/v3/version-ids/ver-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "alertDef": {"id": "al-1", "alertDefProperties": {
                "name": "Cart errors", "enabled": true,
                "priority": "ALERT_DEF_PRIORITY_P2",
                "type": "ALERT_DEF_TYPE_METRIC_THRESHOLD",
                "metricThreshold": {"metricFilter": {"promql": "sum(up)"}, "rules": [{"condition": {"threshold": 3}}]}
            }}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {}, "values": [[1_797_411_600, "1"], [1_797_411_660, "5"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = alert::build(&t, "ver-1", &test_range()).await.unwrap();
    assert_eq!(to_json(&view)["widgets"][0]["type"], "card");
}

#[tokio::test]
async fn dashboard_titles_are_widget_titles_and_gauge_is_stat() {
    let server = MockServer::start().await;
    let dp = |text: &str| serde_json::json!({"dataprime": {"dataprimeQuery": {"text": text}}});
    let dash = serde_json::json!({"dashboard": {"name": "D", "layout": {"sections": [{"rows": [{"widgets": [
        {"title": "Total USD Revenue\u{a0}", "definition": {"gauge": {"unit": "UNIT_USD",
            "query": dp("source logs | groupby c as currency aggregate sum(a) as totalAmount")}}},
        {"title": "Revenue by Currency", "definition": {"barChart": {
            "query": dp("source logs | groupby c as currency aggregate sum(a) as totalAmount")}}}
    ]}]}]}}});
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/dashboards/dashboards/v1/g1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(dash))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&[agg_row(
            serde_json::json!({"currency": "USD", "totalAmount": 295957.97}),
        )])))
        .mount(&server)
        .await;
    let t = target_with_console(&server.uri());
    let view = dashboard::build(&t, "g1", None, Some(&test_range()), Utc::now())
        .await
        .unwrap();
    let v = to_json(&view);
    assert_eq!(v["widgets"][0]["type"], "stat");
    assert_eq!(v["widgets"][0]["title"], "Total USD Revenue");
    assert_eq!(v["widgets"][0]["value"], "$295.96K");
    assert_eq!(v["widgets"][1]["type"], "bars");
    assert_eq!(v["widgets"][1]["title"], "Revenue by Currency");
}
