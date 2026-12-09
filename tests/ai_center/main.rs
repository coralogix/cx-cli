#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::ai_center::code_agents::list_integrations;
use coralogix_cli::commands::ai_center::{
    run_add_policy, run_applications_get, run_applications_list, run_code_agents_integrations,
    run_coverage, run_custom_evaluations_for_application, run_custom_evaluations_list,
    run_evaluations_delete, run_evaluations_list, run_model_pricing_get, run_model_pricing_set,
    run_remove_policy,
};
use coralogix_cli::config::OutputFormat;

const AI: &str = "/mgmt/openapi/5/ai";

#[tokio::test]
async fn applications_list_hits_endpoint() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiApplications": [
                { "id": "a-1", "application": "Prod", "subsystem": "Advisor", "guardrailsIntegrated": true }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_applications_list(&targets, None, None, &[], OutputFormat::Json)
        .await
        .expect("applications list should succeed");
}

#[tokio::test]
async fn applications_list_empty_response() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_applications_list(&targets, None, None, &[], OutputFormat::Text)
        .await
        .expect("empty applications list should succeed");
}

#[tokio::test]
async fn applications_get_hits_id_path() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3/app-123")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "app-123" })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_applications_get(&targets, "app-123", OutputFormat::Json)
        .await
        .expect("applications get should succeed");
}

#[tokio::test]
async fn evaluations_list_forwards_scope_params() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluations/v3")))
        .and(query_param("application", "Prod"))
        .and(query_param("subsystem", "Advisor"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiEvaluations": [] })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_evaluations_list(
        &targets,
        Some("Prod"),
        Some("Advisor"),
        None,
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("evaluations list should succeed");
}

#[tokio::test]
async fn coverage_hits_per_type_endpoint() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluation-counts/v3/per-type")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "counts": { "toxicity": 3 } })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_coverage(&targets, OutputFormat::Json)
        .await
        .expect("coverage should succeed");
}

#[tokio::test]
async fn custom_evaluations_list_and_for_application() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/custom-evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [ { "id": "c-1", "name": "No PII", "applicationIds": ["a-1"] } ]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "{AI}/custom-evaluations/v3/by-application/app-9"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_custom_evaluations_list(&targets, OutputFormat::Json)
        .await
        .expect("custom-evaluations list should succeed");
    run_custom_evaluations_for_application(&targets, "app-9", OutputFormat::Json)
        .await
        .expect("custom-evaluations for-application should succeed");
}

#[tokio::test]
async fn model_pricing_get_and_set() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/model-pricing/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "prices": {} })))
        .mount(&server)
        .await;
    // `set` reads the model→price map from stdin and must wrap it as {"prices": …}.
    Mock::given(method("PUT"))
        .and(path(format!("{AI}/model-pricing/v3")))
        .and(body_json(
            json!({ "prices": { "gpt-4o": { "inputPricePerMillionTokens": 2.5 } } }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_model_pricing_get(&targets, OutputFormat::Json)
        .await
        .expect("model-pricing get should succeed");

    let dir = std::env::temp_dir();
    let file = dir.join("cx_ai_center_pricing_test.json");
    std::fs::write(
        &file,
        json!({ "gpt-4o": { "inputPricePerMillionTokens": 2.5 } }).to_string(),
    )
    .unwrap();
    run_model_pricing_set(&targets, file.to_str().unwrap(), OutputFormat::Json)
        .await
        .expect("model-pricing set should succeed");
    let _ = std::fs::remove_file(&file);
}

#[tokio::test]
async fn evaluations_delete_uses_delete_verb() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{AI}/evaluations/v3/e-1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_evaluations_delete(&targets, "e-1", OutputFormat::Json)
        .await
        .expect("evaluations delete should succeed");
}

#[tokio::test]
async fn add_and_remove_policy_use_link_routes() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!(
            "{AI}/custom-evaluations/v3/c-1/applications/a-1"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!(
            "{AI}/custom-evaluations/v3/c-1/applications/a-1"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_add_policy(&targets, "c-1", "a-1", OutputFormat::Json)
        .await
        .expect("add-policy should succeed");
    run_remove_policy(&targets, "c-1", "a-1", OutputFormat::Json)
        .await
        .expect("remove-policy should succeed");
}

const PROMQL: &str = "/metrics/api/v1/query";

fn vector(result: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "status": "success",
        "data": { "resultType": "vector", "result": result }
    }))
}

async fn mount_code_agents(server: &MockServer, marks: ResponseTemplate, times: u64) {
    Mock::given(method("GET"))
        .and(path(format!("{AI}/code-agents/v3")))
        .respond_with(marks)
        .expect(times)
        .mount(server)
        .await;
}

async fn mount_probe(server: &MockServer, query: &str, resp: ResponseTemplate, times: u64) {
    Mock::given(method("GET"))
        .and(path(PROMQL))
        .and(query_param("query", query))
        .respond_with(resp)
        .with_priority(1)
        .expect(times)
        .mount(server)
        .await;
}

async fn mount_empty_probes(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(PROMQL))
        .respond_with(vector(json!([])))
        .with_priority(10)
        .mount(server)
        .await;
}

#[tokio::test]
async fn code_agents_integrations_merge_marks_and_probe_evidence() {
    let server = MockServer::start().await;
    mount_code_agents(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({
            "codeAgents": [
                { "product": "CURSOR", "integrationTypes": ["CORALOGIX_HOOK", "VENDOR_TEAM_API"] },
                { "product": "OPENCLAW", "integrationTypes": ["NATIVE_OTLP"] }
            ]
        })),
        1,
    )
    .await;
    mount_probe(
        &server,
        "count(max_over_time(cursor_member_info[10d]))",
        vector(json!([])),
        0,
    )
    .await;
    mount_probe(
        &server,
        "count(max_over_time(claude_code_session_repo_info[10d]))",
        vector(json!([{ "metric": {}, "value": [1, "4"] }])),
        1,
    )
    .await;
    mount_probe(
        &server,
        "count(max_over_time(openai_analytics_codex_credits[10d]))",
        ResponseTemplate::new(500).set_body_string("boom"),
        1,
    )
    .await;
    mount_empty_probes(&server).await;

    let target = common::test_target("test-profile", &server.uri());
    let v = list_integrations(&target.client, "test-profile")
        .await
        .expect("code agents integrations should succeed");
    assert_eq!(
        v,
        json!({
            "integrations": [
                { "product": "CLAUDE_CODE", "integration_types": ["CORALOGIX_HOOK"] },
                { "product": "CURSOR", "integration_types": ["CORALOGIX_HOOK", "VENDOR_TEAM_API"] }
            ],
            "unverified": [
                { "product": "CODEX", "integration_type": "VENDOR_ANALYTICS_API" }
            ]
        })
    );
}

#[tokio::test]
async fn code_agents_integrations_warn_when_marks_unreadable() {
    let server = MockServer::start().await;
    mount_code_agents(
        &server,
        ResponseTemplate::new(500).set_body_string("down"),
        1,
    )
    .await;
    mount_probe(
        &server,
        "count(max_over_time(cursor_org_members[10d]))",
        vector(json!([{ "metric": {}, "value": [1, "12"] }])),
        1,
    )
    .await;
    mount_empty_probes(&server).await;

    let target = common::test_target("test-profile", &server.uri());
    let v = list_integrations(&target.client, "test-profile")
        .await
        .expect("a marks failure alone is only a warning");
    assert_eq!(
        v["integrations"],
        json!([{ "product": "CURSOR", "integration_types": ["VENDOR_ORG_API"] }])
    );
    assert_eq!(v["unverified"], json!([]));
    assert!(v["warnings"][0]
        .as_str()
        .unwrap()
        .contains("detection probes"));
}

#[tokio::test]
async fn code_agents_integrations_fail_when_nothing_is_readable() {
    let server = MockServer::start().await;
    mount_code_agents(
        &server,
        ResponseTemplate::new(401).set_body_string("nope"),
        1,
    )
    .await;
    Mock::given(method("GET"))
        .and(path(PROMQL))
        .respond_with(ResponseTemplate::new(401).set_body_string("nope"))
        .expect(14)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    assert!(run_code_agents_integrations(&targets, OutputFormat::Json)
        .await
        .is_err());
}

#[tokio::test]
async fn code_agents_integrations_fan_out_across_profiles() {
    let a = MockServer::start().await;
    let b = MockServer::start().await;
    for server in [&a, &b] {
        mount_code_agents(
            server,
            ResponseTemplate::new(200).set_body_json(json!({
                "codeAgents": [{ "product": "CODEX", "integrationTypes": ["NATIVE_OTLP"] }]
            })),
            3,
        )
        .await;
        mount_empty_probes(server).await;
    }

    let targets = vec![
        common::test_target("prod", &a.uri()),
        common::test_target("staging", &b.uri()),
    ];
    for output in [OutputFormat::Json, OutputFormat::Toon, OutputFormat::Text] {
        run_code_agents_integrations(&targets, output)
            .await
            .expect("multi-profile render should succeed");
    }
}

#[tokio::test]
async fn code_agents_integrations_text_shows_unverified_and_warnings() {
    let server = MockServer::start().await;
    mount_code_agents(&server, ResponseTemplate::new(503), 1).await;
    mount_probe(
        &server,
        "count(max_over_time(cursor_org_members[10d]))",
        vector(json!([{ "metric": {}, "value": [1, "12"] }])),
        1,
    )
    .await;
    mount_probe(
        &server,
        "count(max_over_time(openai_analytics_codex_credits[10d]))",
        ResponseTemplate::new(500),
        1,
    )
    .await;
    mount_empty_probes(&server).await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_code_agents_integrations(&targets, OutputFormat::Text)
        .await
        .expect("text render should succeed");
}
