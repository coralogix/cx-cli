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
