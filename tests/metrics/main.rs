#[path = "../common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use assert_cmd::Command;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param_contains};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::metrics::{
    run_count_label_values, run_get_labels, run_query, run_query_range, run_search,
};
use coralogix_cli::config::OutputFormat;
use coralogix_cli::safety::AGENT_ENV_VARS;

#[tokio::test]
async fn instant_query_returns_samples() {
    let server = MockServer::start().await;

    let body = json!({
        "status": "success",
        "data": {
            "resultType": "vector",
            "result": [
                {
                    "metric": { "__name__": "up", "instance": "localhost:9090" },
                    "value": [1719000000, "1"]
                },
                {
                    "metric": { "__name__": "up", "instance": "localhost:9091" },
                    "value": [1719000000, "0"]
                }
            ]
        }
    });

    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_query(&targets, "up", None, OutputFormat::Json)
        .await
        .expect("run_query (instant) should succeed");
}

#[tokio::test]
async fn range_query_returns_series() {
    let server = MockServer::start().await;

    let body = json!({
        "status": "success",
        "data": {
            "resultType": "matrix",
            "result": [
                {
                    "metric": { "__name__": "http_requests_total", "method": "GET" },
                    "values": [
                        [1719000000, "100"],
                        [1719000060, "105"],
                        [1719000120, "112"]
                    ]
                }
            ]
        }
    });

    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_query_range(
        &targets,
        "http_requests_total",
        "2024-06-22T00:00:00Z",
        "2024-06-22T01:00:00Z",
        "60s",
        OutputFormat::Json,
    )
    .await
    .expect("run_query_range should succeed");
}

#[tokio::test]
async fn search_by_name_pattern() {
    let server = MockServer::start().await;

    let body = json!({
        "status": "success",
        "data": [
            "http_requests_total",
            "http_request_duration_seconds",
            "http_response_size_bytes"
        ]
    });

    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/label/__name__/values"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_search(&targets, Some("http_*"), None, OutputFormat::Json)
        .await
        .expect("run_search by name should succeed");
}

#[tokio::test]
async fn search_by_name_with_trailing_slash_endpoint() {
    // Regression: an endpoint with a trailing slash must not produce a `//`
    // in the request path (which the metrics proxy rejects with 404).
    let server = MockServer::start().await;

    let body = json!({
        "status": "success",
        "data": ["http_requests_total"]
    });

    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/label/__name__/values"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    // Append a trailing slash to the base URL - this previously yielded a
    // `//metrics/...` request path that missed the mock and 404'd in prod.
    let base_with_slash = format!("{}/", server.uri());
    let target = common::test_target("test-profile", &base_with_slash);
    let targets = vec![target];

    run_search(&targets, Some("http_*"), None, OutputFormat::Json)
        .await
        .expect("run_search should succeed even with a trailing-slash endpoint");
}

#[tokio::test]
async fn search_by_description() {
    let server = MockServer::start().await;

    let body = json!({
        "results": [
            {
                "metric_name": "http_requests_total",
                "description": "Total number of HTTP requests",
                "metric_type": "counter",
                "metric_suffixes": ["_total"],
                "similarity_score": 0.95
            }
        ]
    });

    Mock::given(method("POST"))
        .and(path("/api/v1/semantic-search/metrics"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_search(
        &targets,
        None,
        Some("total HTTP requests"),
        OutputFormat::Json,
    )
    .await
    .expect("run_search by description should succeed");
}

#[tokio::test]
async fn range_query_toon_output() {
    let server = MockServer::start().await;

    let body = json!({
        "status": "success",
        "data": {
            "resultType": "matrix",
            "result": [
                {
                    "metric": { "__name__": "http_requests_total", "method": "GET" },
                    "values": [
                        [1719000000, "100"],
                        [1719000060, "105"],
                        [1719000120, "112"]
                    ]
                }
            ]
        }
    });

    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query_range"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_query_range(
        &targets,
        "http_requests_total",
        "2024-06-22T00:00:00Z",
        "2024-06-22T01:00:00Z",
        "60s",
        OutputFormat::Toon,
    )
    .await
    .expect("run_query_range with agents output should succeed");
}

#[tokio::test]
async fn get_labels_for_metric() {
    let server = MockServer::start().await;

    let body = json!({
        "status": "success",
        "data": ["__name__", "instance", "job", "method", "status"]
    });

    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/labels"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_get_labels(&targets, "http_requests_total", OutputFormat::Json)
        .await
        .expect("run_get_labels should succeed");
}

// ── count-label-values ───────────────────────────────────────────────────────

async fn mount_labels(server: &MockServer, labels: &[&str]) {
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/labels"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"status": "success", "data": labels})),
        )
        .mount(server)
        .await;
}

async fn mount_count(server: &MockServer, label: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .and(query_param_contains("query", format!("by ({label})")))
        .respond_with(response)
        .mount(server)
        .await;
}

fn count(n: u64) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "status": "success",
        "data": {"resultType": "vector", "result": [
            {"metric": {}, "value": [1719000000, n.to_string()]}
        ]}
    }))
}

fn no_samples() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "status": "success", "data": {"resultType": "vector", "result": []}
    }))
}

/// The bearer token and the PromQL query (or the path) of every metrics request.
async fn metrics_requests(server: &MockServer) -> Vec<(String, String)> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().starts_with("/metrics/"))
        .map(|r| {
            let token = r.headers["authorization"].to_str().unwrap().to_string();
            let query = r.url.query_pairs().find(|(k, _)| k == "query");
            let text = query.map_or(r.url.path().to_string(), |(_, v)| v.into_owned());
            (token, text)
        })
        .collect()
}

#[tokio::test]
async fn count_label_values_sends_one_query_per_label() {
    let server = MockServer::start().await;
    mount_labels(&server, &["__name__", "job", "method"]).await;
    mount_count(&server, "job", count(2)).await;
    mount_count(&server, "method", count(4)).await;

    let targets = vec![common::test_target("a", &server.uri())];
    run_count_label_values(
        &targets,
        "http_requests_total",
        Some("{service=\"checkout\"}"),
        900,
        OutputFormat::Json,
    )
    .await
    .expect("run_count_label_values should succeed");

    let queries: Vec<String> = metrics_requests(&server)
        .await
        .into_iter()
        .map(|(_, q)| q)
        .collect();
    let select = "__name__=\"http_requests_total\",service=\"checkout\"";
    assert_eq!(
        queries,
        [
            "/metrics/api/v1/labels".to_string(),
            format!("count(count by (job) (last_over_time({{{select},job!=\"\"}}[900s])))"),
            format!("count(count by (method) (last_over_time({{{select},method!=\"\"}}[900s])))"),
        ]
    );
    let requests = server.received_requests().await.unwrap();
    let labels = requests
        .iter()
        .find(|r| r.url.path().ends_with("/labels"))
        .unwrap();
    let param = |name: &str| {
        let (_, v) = labels.url.query_pairs().find(|(k, _)| k == name).unwrap();
        v.into_owned()
    };
    assert_eq!(param("match[]"), format!("{{{select}}}"));
    let time = |name| chrono::DateTime::parse_from_rfc3339(&param(name)).unwrap();
    assert_eq!((time("end") - time("start")).num_seconds(), 900);
}

/// Every answer is delayed, so a concurrent run would interleave the profiles.
#[tokio::test]
async fn count_label_values_finishes_one_profile_before_the_next() {
    let server = MockServer::start().await;
    mount_labels(&server, &["job", "method"]).await;
    let delay = std::time::Duration::from_millis(50);
    mount_count(&server, "job", count(2).set_delay(delay)).await;
    mount_count(&server, "method", count(4).set_delay(delay)).await;

    let targets = vec![
        common::test_target_with_token("a", &server.uri(), "key-a"),
        common::test_target_with_token("b", &server.uri(), "key-b"),
    ];
    let start = std::time::Instant::now();
    run_count_label_values(&targets, "up", None, 300, OutputFormat::Toon)
        .await
        .expect("both profiles should succeed");
    assert!(start.elapsed() >= delay * 4, "queries must not overlap");

    let tokens: Vec<String> = metrics_requests(&server)
        .await
        .into_iter()
        .map(|(token, _)| token)
        .collect();
    let (a, b) = ("Bearer key-a", "Bearer key-b");
    assert_eq!(tokens, [a, a, a, b, b, b]);
}

#[tokio::test]
async fn count_label_values_overload_also_stops_the_next_profiles() {
    for (status, requests_for_b) in [(429, 0), (503, 0), (403, 2)] {
        let failing = MockServer::start().await;
        Mock::given(path("/metrics/api/v1/labels"))
            .respond_with(ResponseTemplate::new(status))
            .mount(&failing)
            .await;
        let healthy = MockServer::start().await;
        mount_labels(&healthy, &["job"]).await;
        mount_count(&healthy, "job", count(1)).await;

        let targets = vec![
            common::test_target("a", &failing.uri()),
            common::test_target("b", &healthy.uri()),
        ];
        let result = run_count_label_values(&targets, "up", None, 300, OutputFormat::Json).await;
        assert_eq!(result.is_ok(), requests_for_b > 0, "status {status}");
        assert_eq!(
            metrics_requests(&healthy).await.len(),
            requests_for_b,
            "status {status}"
        );

        // The healthy profile first: its counts are complete, the run is not.
        let targets = [targets[1].clone(), targets[0].clone()];
        let result = run_count_label_values(&targets, "up", None, 300, OutputFormat::Json).await;
        assert_eq!(result.is_ok(), requests_for_b > 0, "status {status}");
    }
}

#[tokio::test]
async fn count_label_values_rejects_filters_in_the_metric_name() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("a", &server.uri())];
    let err = run_count_label_values(&targets, "up{job=\"api\"}", None, 300, OutputFormat::Json)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("--selector"), "{err}");
    assert!(metrics_requests(&server).await.is_empty());
}

// ── Through the real binary ──────────────────────────────────────────────────

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A CX_HOME with one default profile that points at `base_url`.
fn home_for(base_url: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let home = std::env::temp_dir().join(format!("cx_metrics_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let profiles = home.join(".cx").join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    fs::write(
        profiles.join("a.toml"),
        format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"test-key\"\nregion = \"{base_url}\"\nconsole_url = \"https://team.example.com\"\n"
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

/// `cx` outside agent mode, whatever agent runs the tests. Stdin is not a terminal.
fn cx(home: &Path) -> Command {
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", home).env("NO_COLOR", "1");
    for var in ["CX_API_KEY", "CX_REGION", "CX_PROFILE"]
        .iter()
        .chain(AGENT_ENV_VARS)
    {
        cmd.env_remove(var);
    }
    cmd
}

fn run(cmd: &mut Command, args: &[&str]) -> (bool, String, String) {
    let out = cmd.args(args).output().expect("run cx");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn count_label_values_prints_a_partial_result_and_fails() {
    let server = MockServer::start().await;
    mount_labels(&server, &["job", "method", "route"]).await;
    mount_count(&server, "job", count(2)).await;
    mount_count(&server, "method", ResponseTemplate::new(429)).await;
    let home = home_for(&server.uri());

    let args = ["metrics", "count-label-values", "http_requests_total", "-o"];
    let (ok, stdout, stderr) = run(cx(&home).args(args), &["json"]);
    assert!(!ok, "a partial result must not look complete");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap(),
        json!([
            {"label": "job", "distinct_values": 2},
            {"label": "method", "distinct_values": null},
            {"label": "route", "distinct_values": null},
        ])
    );
    assert!(
        stderr.contains("Partial result") && stderr.contains("1 of 3 labels"),
        "{stderr}"
    );
    assert_eq!(
        metrics_requests(&server).await.len(),
        3,
        "nothing is sent after the first error"
    );

    let (ok, stdout, _) = run(cx(&home).args(args), &["text"]);
    assert!(!ok);
    assert!(
        stdout.contains("Distinct values") && stdout.contains("not counted"),
        "{stdout}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn count_label_values_works_in_read_only_mode_and_shows_unused_labels_as_zero() {
    let server = MockServer::start().await;
    mount_labels(&server, &["job", "old_label"]).await;
    mount_count(&server, "job", count(2)).await;
    mount_count(&server, "old_label", no_samples()).await;
    let home = home_for(&server.uri());

    let (ok, stdout, stderr) = run(
        &mut cx(&home),
        &[
            "--read-only",
            "metrics",
            "count-label-values",
            "up",
            "-o",
            "toon",
        ],
    );
    assert!(ok, "{stderr}");
    assert!(
        stdout.contains("job,2") && stdout.contains("old_label,0"),
        "{stdout}"
    );
}

// ── Queries that join many sub-queries ───────────────────────────────────────

fn many_branches() -> String {
    let branches: Vec<String> = (0..40)
        .map(|i| format!("count(count by (l{i}) (http_requests_total))"))
        .collect();
    format!("sort_desc({})", branches.join("\nor "))
}

#[tokio::test(flavor = "multi_thread")]
async fn many_joined_sub_queries_are_refused_before_any_metrics_request() {
    let server = MockServer::start().await;
    let home = home_for(&server.uri());
    let expr = many_branches();

    for command in ["query", "query-range"] {
        for output in ["text", "json", "toon", "visualize"] {
            for agent in [true, false] {
                let mut cmd = cx(&home);
                if agent {
                    cmd.env("CX_AGENT_MODE", "1");
                }
                let (ok, stdout, stderr) =
                    run(&mut cmd, &["metrics", command, &expr, "-o", output]);
                let case = format!("{command} -o {output}, agent {agent}: {stderr}");
                assert!(!ok, "{case}");
                assert!(stdout.is_empty(), "{case}");
                assert!(stderr.contains("The query was not sent"), "{case}");
                assert!(stderr.contains("cx metrics count-label-values"), "{case}");
                assert_eq!(stderr.contains("--yes"), !agent, "{case}");
            }
        }
    }
    assert_eq!(metrics_requests(&server).await, []);
}

#[tokio::test(flavor = "multi_thread")]
async fn yes_sends_a_query_with_many_joined_sub_queries() {
    let server = MockServer::start().await;
    Mock::given(path("/metrics/api/v1/query"))
        .respond_with(count(1))
        .expect(1)
        .mount(&server)
        .await;
    let home = home_for(&server.uri());
    let expr = many_branches();
    let (ok, _, stderr) = run(&mut cx(&home), &["metrics", "query", &expr, "--yes"]);
    assert!(ok, "{stderr}");
    assert!(stderr.contains("auto-approved via --yes"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_few_joined_sub_queries_are_sent_untouched() {
    let server = MockServer::start().await;
    Mock::given(path("/metrics/api/v1/query"))
        .respond_with(count(1))
        .mount(&server)
        .await;
    let home = home_for(&server.uri());
    for expr in ["a or vector(0)", "a or b or c"] {
        let mut cmd = cx(&home);
        cmd.env("CX_AGENT_MODE", "1");
        let (ok, _, stderr) = run(&mut cmd, &["metrics", "query", expr]);
        assert!(ok, "{stderr}");
        let sent = metrics_requests(&server).await;
        assert_eq!(sent.last().unwrap().1, expr);
    }
}
