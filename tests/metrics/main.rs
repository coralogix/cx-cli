#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::metrics::{run_get_labels, run_query, run_query_range, run_search};
use coralogix_cli::config::OutputFormat;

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

/// Run `cx metrics query up[5m]` against a mock that returns `result` and
/// give back stdout.
async fn raw_samples_output(result: serde_json::Value, format: &str) -> String {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/metrics/api/v1/query"))
        .and(query_param("query", "up[5m]"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": { "resultType": "matrix", "result": result }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let home = std::env::temp_dir().join(format!("cx_metrics_{}", server.address().port()));
    let out = assert_cmd::Command::cargo_bin("cx")
        .expect("cx binary should build")
        .env("CX_HOME", &home)
        .env("CX_API_KEY", "test-key")
        .env("CX_REGION", server.uri())
        .env("NO_COLOR", "1")
        .env_remove("CX_PROFILE")
        .args(["metrics", "query", "up[5m]", "-o", format])
        .output()
        .expect("run cx");
    let _ = std::fs::remove_dir_all(&home);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{format}: {stderr}");
    String::from_utf8(out.stdout).unwrap()
}

#[tokio::test]
async fn instant_query_of_a_range_selector_prints_raw_samples() {
    let result = json!([
        {
            "metric": { "job": "api" },
            "values": [[1719014400.123, "1"], [1719014415.123, "0"]]
        }
    ]);

    let out = raw_samples_output(result.clone(), "json").await;
    let rows: serde_json::Value = serde_json::from_str(&out).expect("json output");
    assert_eq!(rows, result);

    let out = raw_samples_output(result.clone(), "toon").await;
    assert!(out.contains("{job,timestamp,value}"), "{out}");
    assert!(out.contains("2024-06-22T00:00:15.123Z"), "{out}");

    let out = raw_samples_output(result, "text").await;
    for cell in ["Timestamp", "1719014400.123", "1719014415.123"] {
        assert!(out.contains(cell), "{cell}: {out}");
    }
}

#[tokio::test]
async fn instant_query_of_a_range_selector_without_samples() {
    assert_eq!(raw_samples_output(json!([]), "json").await.trim(), "[]");
    assert_eq!(raw_samples_output(json!([]), "toon").await.trim(), "[]");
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

// ── Queries that join many sub-queries ───────────────────────────────────────

/// Through the real binary, so the check in `main.rs` is covered for both
/// commands and for `-o visualize`, which skips the normal handlers.
#[tokio::test(flavor = "multi_thread")]
async fn many_or_joins_are_refused_before_any_request() {
    let server = MockServer::start().await;
    let home = std::env::temp_dir().join(format!("cx_metrics_joins_{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let expr = (0..40)
        .map(|i| format!("count(count by (l{i}) (http_requests_total))"))
        .collect::<Vec<_>>()
        .join("\nor ");
    for command in ["query", "query-range"] {
        for output in ["json", "visualize"] {
            let out = assert_cmd::Command::cargo_bin("cx")
                .unwrap()
                .env("CX_HOME", &home)
                .env("CX_AGENT_MODE", "1")
                .args(["metrics", command, &expr, "-o", output])
                .args(["--api-key", "fake", "--region", &server.uri()])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{command} -o {output}");
            assert!(stderr.contains("The query was not sent"), "{stderr}");
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// `--yes` sends the query anyway; the agent error leaves `--yes` out and
/// the error for a person names it.
#[tokio::test(flavor = "multi_thread")]
async fn many_or_joins_follow_yes_and_agent_mode() {
    let server = MockServer::start().await;
    Mock::given(path("/metrics/api/v1/query"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"status": "success", "data": {"resultType": "vector", "result": []}}),
        ))
        .mount(&server)
        .await;
    let home = std::env::temp_dir().join(format!("cx_metrics_yes_{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let expr = (0..40)
        .map(|i| format!("m{i}"))
        .collect::<Vec<_>>()
        .join(" or ");
    let run = |agent: bool, yes: bool| {
        let mut cmd = assert_cmd::Command::cargo_bin("cx").unwrap();
        cmd.env("CX_HOME", &home);
        for var in coralogix_cli::safety::AGENT_ENV_VARS {
            cmd.env_remove(var);
        }
        if agent {
            cmd.env("CX_AGENT_MODE", "1");
        }
        cmd.args(["metrics", "query", &expr, "-o", "json"]).args([
            "--api-key",
            "fake",
            "--region",
            &server.uri(),
        ]);
        if yes {
            cmd.arg("--yes");
        }
        cmd.output().unwrap()
    };
    let agent = run(true, false);
    let agent_err = String::from_utf8_lossy(&agent.stderr);
    assert!(
        agent_err.contains("The query was not sent") && !agent_err.contains("--yes"),
        "{agent_err}"
    );
    let person = run(false, false);
    let person_err = String::from_utf8_lossy(&person.stderr);
    assert!(person_err.contains("Pass --yes"), "{person_err}");
    assert!(server.received_requests().await.unwrap().is_empty());
    let sent = run(true, true);
    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}
