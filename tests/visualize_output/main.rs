//! `-o visualize` on the existing commands, run through the real `cx` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use assert_cmd::Command;
use serde_json::{json, Value};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

static COUNTER: AtomicU32 = AtomicU32::new(0);

const UNSUPPORTED: &str = "`-o visualize` works only with: logs, spans, metrics query, metrics query-range, views get, dashboards get, cases get, alerts get";

/// A CX_HOME with one default profile that points at `base_url`.
fn home_for(base_url: &str, extra: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let home = std::env::temp_dir().join(format!("cx_vis_out_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let profiles = home.join(".cx").join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    fs::write(
        profiles.join("a.toml"),
        format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"test-key\"\nregion = \"{base_url}\"\nconsole_url = \"https://team.example.com\"\n{extra}"
        ),
    )
    .unwrap();
    fs::write(
        home.join(".cx").join("config.toml"),
        "default_profile = \"a\"\n",
    )
    .unwrap();
    home
}

fn cx(home: &Path) -> Command {
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", home)
        .env("NO_COLOR", "1")
        .env_remove("CX_API_KEY")
        .env_remove("CX_REGION")
        .env_remove("CX_PROFILE");
    cmd
}

fn run(home: &Path, args: &[&str]) -> (bool, String, String) {
    let out = cx(home).args(args).output().expect("run cx");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn ndjson(rows: &[String]) -> String {
    let mut lines = vec![r#"{"queryId":{"queryId":"q"}}"#.to_string()];
    if !rows.is_empty() {
        lines.push(format!(
            r#"{{"result":{{"results":[{}]}}}}"#,
            rows.join(",")
        ));
    }
    lines.join("\n")
}

fn log_row(severity: &str, message: &str) -> String {
    json!({
        "metadata": [{"key": "severity", "value": severity}, {"key": "timestamp", "value": "2026-12-16T09:59:01Z"}],
        "labels": [{"key": "subsystemname", "value": "checkout"}],
        "userData": json!({"message": message}).to_string(),
    })
    .to_string()
}

async fn logs_server() -> MockServer {
    let server = MockServer::start().await;
    let hist = json!({"metadata": [], "labels": [], "userData": json!({"t": "2026-12-16T09:10:00Z", "s": "Error", "n": 3}).to_string()}).to_string();
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .and(body_string_contains("groupby roundTime"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ndjson(&[hist])))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/dataprime/query"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(ndjson(&[log_row("5", "payment failed")])),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn logs_visualize_draws_histogram_and_rows() {
    let server = logs_server().await;
    let home = home_for(&server.uri(), "");
    let (ok, out, err) = run(
        &home,
        &["logs", "filter $m.severity == ERROR", "-o", "visualize"],
    );
    assert!(ok, "{err}");
    assert!(out.contains("Logs over time by severity"), "{out}");
    assert!(out.contains("payment failed"), "{out}");
    assert!(out.contains("https://team.example.com/"), "{out}");
}

#[tokio::test]
async fn logs_text_and_json_are_unchanged() {
    let server = logs_server().await;
    let home = home_for(&server.uri(), "");
    let (ok, out, err) = run(&home, &["logs", "limit 1", "-o", "text"]);
    assert!(ok, "{err}");
    assert!(out.contains("payment failed"), "{out}");
    assert!(!out.contains("Logs over time"), "{out}");
    let (ok, out, err) = run(&home, &["logs", "limit 1", "-o", "json"]);
    assert!(ok, "{err}");
    let rows: Value = serde_json::from_str(&out).expect("json output");
    assert!(rows.is_array(), "{out}");
}

#[tokio::test]
async fn metrics_query_draws_one_value_as_stat() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": {"resultType": "vector", "result": [
                {"metric": {}, "value": [1_797_411_600, "16"]}
            ]}
        })))
        .mount(&server)
        .await;
    let home = home_for(&server.uri(), "");
    let (ok, out, err) = run(&home, &["metrics", "query", "count(up)", "-o", "visualize"]);
    assert!(ok, "{err}");
    assert!(out.contains("(instant)"), "{out}");
    assert!(out.contains("16"), "{out}");
}

#[tokio::test]
async fn metrics_query_of_a_range_vector_says_why_it_is_not_drawn() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {}, "values": [[1_797_411_600, "16"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let home = home_for(&server.uri(), "");
    let (ok, _, err) = run(&home, &["metrics", "query", "up[5m]", "-o", "visualize"]);
    assert!(!ok);
    assert!(err.contains("returns a range vector"), "{err}");
}

#[tokio::test]
async fn metrics_query_range_draws_lines() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": {"resultType": "matrix", "result": [
                {"metric": {"service": "cart"}, "values": [[1_797_411_600, "1"], [1_797_411_660, "3"]]},
                {"metric": {"service": "pay"}, "values": [[1_797_411_600, "2"], [1_797_411_660, "2"]]}
            ]}
        })))
        .mount(&server)
        .await;
    let home = home_for(&server.uri(), "");
    let (ok, out, err) = run(
        &home,
        &[
            "metrics",
            "query-range",
            "up",
            "--start",
            "now-1h",
            "-o",
            "visualize",
        ],
    );
    assert!(ok, "{err}");
    assert!(out.contains("Value by service over time"), "{out}");
    assert!(out.contains("cart") && out.contains("pay"), "{out}");
}

#[tokio::test]
async fn views_get_visualize_draws_the_saved_view() {
    let server = logs_server().await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/data-exploration/views/v1/views/v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "v1", "name": "Errors",
            "searchQuery": {"query": "error"},
            "timeSelection": {"quickSelection": {"caption": "Last 15 minutes", "seconds": 900}}
        })))
        .mount(&server)
        .await;
    let home = home_for(&server.uri(), "");
    let (ok, out, err) = run(&home, &["views", "get", "v1", "-o", "visualize"]);
    assert!(ok, "{err}");
    assert!(out.starts_with("Errors ·"), "{out}");
    assert!(out.contains("(last 15m)"), "{out}");
}

#[test]
fn spans_trace_routes_to_the_trace_builder() {
    let home = home_for("http://127.0.0.1:9", "");
    let (ok, _, err) = run(&home, &["spans", "--trace", "204e2", "-o", "visualize"]);
    assert!(!ok);
    assert!(
        err.contains("use at least 8 characters of the trace ID"),
        "{err}"
    );
}

#[test]
fn visualize_on_an_unsupported_command_is_an_error() {
    let home = home_for("http://127.0.0.1:9", "");
    for args in [
        &["iam", "api-keys", "list", "-o", "visualize"][..],
        &["schema", "-o", "visualize"],
        &["metrics", "search", "--name", "up", "-o", "visualize"],
    ] {
        let (ok, out, err) = run(&home, args);
        assert!(!ok, "{args:?}");
        assert!(out.is_empty(), "{args:?}: {out}");
        assert!(err.contains(UNSUPPORTED), "{args:?}: {err}");
    }
}

#[test]
fn visualize_flags_need_visualize_output() {
    let home = home_for("http://127.0.0.1:9", "");
    for (args, flag) in [
        (&["logs", "limit 1", "--open"][..], "--open"),
        (&["metrics", "query", "up", "--open"], "--open"),
        (&["spans", "--trace", "204e20e985d1"], "--trace"),
        (&["dashboards", "get", "d1", "--widget", "CPU"], "--widget"),
        (&["views", "get", "v1", "--start", "now-6h"], "--start"),
        (
            &["alerts", "get", "a1", "-o", "json", "--end", "now"],
            "--end",
        ),
    ] {
        let (ok, _, err) = run(&home, args);
        assert!(!ok, "{args:?}");
        assert!(
            err.contains(&format!("{flag} needs -o visualize")),
            "{args:?}: {err}"
        );
    }
}

#[test]
fn cases_get_has_no_range_flags() {
    let home = home_for("http://127.0.0.1:9", "");
    let (ok, _, err) = run(
        &home,
        &[
            "cases",
            "get",
            "CASE-1",
            "--start",
            "now-6h",
            "-o",
            "visualize",
        ],
    );
    assert!(!ok);
    assert!(err.contains("unexpected argument '--start'"), "{err}");
}

#[test]
fn visualize_command_is_gone() {
    let home = home_for("http://127.0.0.1:9", "");
    let (ok, _, err) = run(&home, &["visualize", "logs", "x"]);
    assert!(!ok);
    assert!(err.contains("unrecognized subcommand 'visualize'"), "{err}");
}
