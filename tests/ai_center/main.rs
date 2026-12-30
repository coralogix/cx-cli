#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use clap::ValueEnum;
use coralogix_cli::commands::ai_center::api::AiCenterApi;
use coralogix_cli::commands::ai_center::code_agents::list_integrations;
use coralogix_cli::commands::ai_center::insights::{
    InsightArea, InsightDashboard, InsightFilters, InsightTab,
};
use coralogix_cli::commands::ai_center::{
    api_name, check_evaluation_target, check_policy_target, run_add_policy, run_applications_get,
    run_applications_list, run_code_agents_integrations, run_code_agents_summary, run_coverage,
    run_evaluations_create, run_evaluations_delete, run_evaluations_list, run_insights,
    run_model_pricing_get, run_model_pricing_remove, run_model_pricing_update, run_remove_policy,
    EvaluationType, PrebuiltEvaluationType,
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
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiApplications": [
                { "id": "a-0", "application": "Prod", "subsystem": "Other" },
                { "id": "a-1", "application": "Prod", "subsystem": "Advisor" }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "{AI}/custom-evaluations/v3/by-application/a-1"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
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
async fn evaluations_list_prebuilt_type_skips_custom() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluations/v3")))
        .and(query_param("evaluationType", "PII"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiEvaluations": [] })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/custom-evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
        .expect(0)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_evaluations_list(
        &targets,
        None,
        None,
        Some(EvaluationType::Prebuilt(PrebuiltEvaluationType::Pii)),
        None,
        None,
        OutputFormat::Text,
    )
    .await
    .expect("evaluations list by prebuilt type should succeed");
}

#[tokio::test]
async fn evaluations_list_custom_type_skips_prebuilt() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiEvaluations": [] })))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/custom-evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [{ "id": "c-1", "name": "Tone", "applicationIds": ["a-1"] }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_evaluations_list(
        &targets,
        None,
        None,
        Some(EvaluationType::CustomEvaluation),
        None,
        None,
        OutputFormat::Text,
    )
    .await
    .expect("evaluations list of custom evaluations should succeed");
}

#[tokio::test]
async fn evaluations_list_unknown_app_has_no_custom_lookup() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiEvaluations": [] })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiApplications": [] })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_evaluations_list(
        &targets,
        Some("Missing"),
        Some("App"),
        None,
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("evaluations list for an unknown app should succeed with no custom evaluations");
}

#[tokio::test]
async fn evaluations_list_finds_app_on_a_later_page() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiEvaluations": [] })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .and(query_param("pageSize", "1000"))
        .and(query_param("pageOffset", "0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiApplications": [
                { "id": "a-0", "application": "Prod", "subsystem": "Other" },
                { "id": "a-1", "application": "Dev", "subsystem": "Advisor" }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .and(query_param("pageOffset", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiApplications": [{ "id": "a-2", "application": "Prod", "subsystem": "Advisor" }]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "{AI}/custom-evaluations/v3/by-application/a-2"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [] })))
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
    .expect("an app on the second page should be found");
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

// ── Model pricing ────────────────────────────────────────────────────

const PRICING: &str = "/mgmt/openapi/5/ai/model-pricing/v3";

fn price(input: f64, output: f64, read: f64, write: f64) -> serde_json::Value {
    json!({
        "inputPricePerMillionTokens": input,
        "outputPricePerMillionTokens": output,
        "cacheReadPricePerMillionTokens": read,
        "cacheWritePricePerMillionTokens": write
    })
}

async fn mock_current(server: &MockServer, prices: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(PRICING))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "pricing": { "id": "p-1", "companyId": "1", "prices": prices }
        })))
        .mount(server)
        .await;
}

async fn mock_put(server: &MockServer, prices: serde_json::Value, times: u64) {
    Mock::given(method("PUT"))
        .and(path(PRICING))
        .and(body_json(json!({ "prices": prices })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "pricing": {} })))
        .expect(times)
        .mount(server)
        .await;
}

async fn mock_no_put(server: &MockServer) {
    Mock::given(method("PUT"))
        .and(path(PRICING))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(server)
        .await;
}

async fn mock_defaults(server: &MockServer, model: &str, body: serde_json::Value, times: u64) {
    Mock::given(method("GET"))
        .and(path(format!("{PRICING}/defaults")))
        .and(query_param("modelNames", model))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(times)
        .mount(server)
        .await;
}

fn pricing_file(tag: &str, body: serde_json::Value) -> std::path::PathBuf {
    let file = std::env::temp_dir().join(format!(
        "cx_ai_center_pricing_{tag}_{}.json",
        std::process::id()
    ));
    std::fs::write(&file, body.to_string()).unwrap();
    file
}

async fn update(server: &MockServer, tag: &str, change: serde_json::Value) -> anyhow::Result<()> {
    let targets = vec![common::test_target("test-profile", &server.uri())];
    let file = pricing_file(tag, change);
    let res = run_model_pricing_update(&targets, file.to_str().unwrap(), OutputFormat::Json).await;
    let _ = std::fs::remove_file(&file);
    res
}

async fn remove(server: &MockServer, models: &[&str]) -> anyhow::Result<()> {
    let targets = vec![common::test_target("test-profile", &server.uri())];
    let models: Vec<String> = models.iter().map(|m| m.to_string()).collect();
    run_model_pricing_remove(&targets, &models, OutputFormat::Json).await
}

#[tokio::test]
async fn model_pricing_get_hits_endpoint() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRICING))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "pricing": { "id": "p-1", "companyId": "1", "prices": {} }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_model_pricing_get(&targets, OutputFormat::Json)
        .await
        .expect("model-pricing get should succeed");
}

#[tokio::test]
async fn update_merges_fields_and_keeps_other_models() {
    let server = MockServer::start().await;
    mock_current(
        &server,
        json!({ "model-a": price(1.0, 2.0, 0.5, 0.25), "model-b": price(3.0, 4.0, 0.0, 0.0) }),
    )
    .await;
    mock_defaults(&server, "model-a", json!({ "prices": {} }), 0).await;
    mock_put(
        &server,
        json!({ "model-a": price(9.0, 2.0, 0.5, 7.0), "model-b": price(3.0, 4.0, 0.0, 0.0) }),
        1,
    )
    .await;

    update(
        &server,
        "merge",
        json!({ "model-a": { "inputPricePerMillionTokens": 9.0, "cacheWritePricePerMillionTokens": 7.0 } }),
    )
    .await
    .expect("update should succeed");
}

#[tokio::test]
async fn update_fills_a_new_model_from_its_default() {
    let server = MockServer::start().await;
    mock_current(&server, json!({ "model-a": price(1.0, 2.0, 0.5, 0.25) })).await;
    // The default leaves out a zero field, as proto3 JSON does.
    mock_defaults(
        &server,
        "model-new",
        json!({ "prices": { "model-new": {
            "inputPricePerMillionTokens": 5.0,
            "outputPricePerMillionTokens": 6.0,
            "cacheReadPricePerMillionTokens": 0.5
        } } }),
        1,
    )
    .await;
    mock_put(
        &server,
        json!({
            "model-a": price(1.0, 2.0, 0.5, 0.25),
            "model-new": {
                "inputPricePerMillionTokens": 1.5,
                "outputPricePerMillionTokens": 6.0,
                "cacheReadPricePerMillionTokens": 0.5,
                "cacheWritePricePerMillionTokens": 0
            }
        }),
        1,
    )
    .await;

    update(
        &server,
        "fill",
        json!({ "model-new": { "inputPricePerMillionTokens": 1.5 } }),
    )
    .await
    .expect("update should fill the new model from its default");
}

#[tokio::test]
async fn update_new_model_with_all_fields_needs_no_default() {
    let server = MockServer::start().await;
    mock_current(&server, json!({})).await;
    mock_defaults(&server, "model-new", json!({ "prices": {} }), 0).await;
    mock_put(
        &server,
        json!({ "model-new": price(1.0, 2.0, 0.0, 0.0) }),
        1,
    )
    .await;

    update(
        &server,
        "full",
        json!({ "model-new": price(1.0, 2.0, 0.0, 0.0) }),
    )
    .await
    .expect("update with all four fields should succeed");
}

#[tokio::test]
async fn update_new_model_without_default_writes_nothing() {
    let server = MockServer::start().await;
    mock_current(&server, json!({ "model-a": price(1.0, 2.0, 0.5, 0.25) })).await;
    mock_defaults(&server, "model-new", json!({ "prices": {} }), 1).await;
    mock_no_put(&server).await;

    let err = update(
        &server,
        "nodefault",
        json!({
            "model-a": { "inputPricePerMillionTokens": 9.0 },
            "model-new": { "inputPricePerMillionTokens": 1.0 }
        }),
    )
    .await
    .expect_err("a new model with no default and missing fields must fail");
    let msg = format!("{err:#}");
    assert!(msg.contains("missing fields"), "{msg}");
    assert!(msg.contains("model-new"), "{msg}");
    assert!(msg.contains("outputPricePerMillionTokens"), "{msg}");
}

#[tokio::test]
async fn update_failed_defaults_get_writes_nothing() {
    let server = MockServer::start().await;
    mock_current(&server, json!({})).await;
    Mock::given(method("GET"))
        .and(path(format!("{PRICING}/defaults")))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    mock_no_put(&server).await;

    update(
        &server,
        "defaultsfail",
        json!({ "model-new": { "inputPricePerMillionTokens": 1.0 } }),
    )
    .await
    .expect_err("a failed defaults GET must fail");
}

#[tokio::test]
async fn update_failed_get_writes_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRICING))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    mock_no_put(&server).await;

    update(
        &server,
        "getfail",
        json!({ "model-a": price(1.0, 2.0, 0.0, 0.0) }),
    )
    .await
    .expect_err("a failed GET must fail");
}

#[tokio::test]
async fn update_rejects_a_bad_file_before_any_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    mock_no_put(&server).await;

    for (tag, body, want) in [
        (
            "unknownfield",
            json!({ "model-a": { "inputPrice": 1.0 } }),
            "unknown field(s) inputPrice",
        ),
        (
            "negative",
            json!({ "model-a": { "inputPricePerMillionTokens": -1.0 } }),
            "must be a non-negative number",
        ),
        ("empty", json!({}), "no models to update"),
        (
            "wrapped",
            json!({ "prices": { "model-a": price(1.0, 1.0, 1.0, 1.0) } }),
            "unknown field(s)",
        ),
    ] {
        let err = update(&server, tag, body)
            .await
            .expect_err("a bad file must fail");
        assert!(format!("{err:#}").contains(want), "{tag}: {err:#}");
    }
}

#[tokio::test]
async fn remove_keeps_the_other_models() {
    let server = MockServer::start().await;
    mock_current(
        &server,
        json!({
            "model-a": price(1.0, 2.0, 0.5, 0.25),
            "model-b": price(3.0, 4.0, 0.0, 0.0),
            "model-c": price(5.0, 6.0, 0.0, 0.0)
        }),
    )
    .await;
    mock_put(&server, json!({ "model-b": price(3.0, 4.0, 0.0, 0.0) }), 1).await;

    remove(&server, &["model-a", "model-c"])
        .await
        .expect("remove should succeed");
}

#[tokio::test]
async fn remove_the_last_model_puts_an_empty_map() {
    let server = MockServer::start().await;
    mock_current(&server, json!({ "model-a": price(1.0, 2.0, 0.5, 0.25) })).await;
    mock_put(&server, json!({}), 1).await;

    remove(&server, &["model-a"])
        .await
        .expect("removing the last model should succeed");
}

#[tokio::test]
async fn remove_unknown_model_writes_nothing() {
    let server = MockServer::start().await;
    mock_current(
        &server,
        json!({ "model-a": price(1.0, 2.0, 0.5, 0.25), "model-b": price(3.0, 4.0, 0.0, 0.0) }),
    )
    .await;
    mock_no_put(&server).await;

    let err = remove(&server, &["model-a", "model-z"])
        .await
        .expect_err("an unknown model must fail");
    let msg = format!("{err:#}");
    assert!(msg.contains("unknown model(s) model-z"), "{msg}");
    assert!(msg.contains("current overrides: model-a, model-b"), "{msg}");
}

#[tokio::test]
async fn remove_failed_get_writes_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PRICING))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    mock_no_put(&server).await;

    remove(&server, &["model-a"])
        .await
        .expect_err("a failed GET must fail");
}

#[tokio::test]
async fn model_names_are_trimmed_and_blank_names_rejected() {
    let server = MockServer::start().await;
    mock_current(&server, json!({ "model-a": price(1.0, 2.0, 0.5, 0.25) })).await;
    mock_put(&server, json!({ "model-a": price(9.0, 2.0, 0.5, 0.25) }), 1).await;
    mock_put(&server, json!({}), 1).await;

    update(
        &server,
        "trim",
        json!({ " model-a ": { "inputPricePerMillionTokens": 9.0 } }),
    )
    .await
    .expect("update should match the trimmed name");
    remove(&server, &[" model-a "])
        .await
        .expect("remove should match the trimmed name");

    let err = update(
        &server,
        "blank",
        json!({ "  ": { "inputPricePerMillionTokens": 1.0 } }),
    )
    .await
    .expect_err("a blank model name must fail");
    assert!(format!("{err:#}").contains("a model name is empty"));
    let err = remove(&server, &[" "])
        .await
        .expect_err("a blank model name must fail");
    assert!(format!("{err:#}").contains("a model name is empty"));
}

fn cx_agent(args: &[&str]) -> std::process::Output {
    let home = std::env::temp_dir().join(format!(
        "cx_ai_center_cli_{}_{}",
        std::process::id(),
        args.join("_").replace(['/', ' '], "_")
    ));
    std::fs::create_dir_all(&home).unwrap();
    let mut cmd = assert_cmd::Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", &home);
    cmd.env("CX_AGENT_MODE", "1");
    cmd.args(["--api-key", "fake", "--region", "us1"]);
    cmd.args(args);
    let out = cmd.output().expect("failed to run cx");
    let _ = std::fs::remove_dir_all(&home);
    out
}

#[test]
fn model_pricing_set_no_longer_exists() {
    let out = cx_agent(&["ai-center", "model-pricing", "set", "--from-file", "x.json"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("unrecognized subcommand 'set'"), "{stderr}");
}

#[test]
fn model_pricing_writes_require_confirmation() {
    for args in [
        &[
            "ai-center",
            "model-pricing",
            "update",
            "--from-file",
            "x.json",
        ][..],
        &["ai-center", "model-pricing", "remove", "--model", "model-a"][..],
    ] {
        let out = cx_agent(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains("requires user confirmation"),
            "{args:?}: {stderr}"
        );
    }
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

// ── Insights ─────────────────────────────────────────────────────────

const INSIGHTS: &str = "/mgmt/api/ai-center/insights/v1";

/// A dashboard's response as the API sends it, unset fields left out.
fn insights_body(rule: &str) -> serde_json::Value {
    json!({
        "insights": [
            {
                "ruleId": rule,
                "dashboard": "INSIGHT_DASHBOARD_CURSOR",
                "meta": {
                    "tab": "INSIGHT_TAB_COST",
                    "severity": "INSIGHT_SEVERITY_MEDIUM",
                    "window": { "from": "2026-12-01T00:00:00.000Z", "to": "2026-12-08T00:00:00.000Z" }
                },
                "output": { "idle_share": 0.25 },
                "thresholds": [{
                    "param": "idle_share", "value": 0.3, "defaultValue": 0.2,
                    "type": "INSIGHT_THRESHOLD_TYPE_RATIO"
                }],
                "alert": { "alertId": "al-1", "alertUrl": "/alerts/al-1" },
                "canCreateAlert": true
            },
            { "ruleId": "cursor.hidden", "hidden": { "by": "u" } }
        ],
        "computedAt": "2026-12-08T03:00:00.000Z"
    })
}

#[tokio::test]
async fn insights_area_is_one_get_passed_through() {
    let server = MockServer::start().await;
    let body = json!({
        "insights": [insights_body("compliance.a")["insights"][0].clone()],
        "computedAt": {
            "INSIGHT_DASHBOARD_OPENAI_COMPLIANCE": "2026-12-08T03:00:00.000Z",
            "INSIGHT_DASHBOARD_CODEX_COMPLIANCE": null
        }
    });
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/compliance")))
        .and(query_param_is_missing("dashboard"))
        .and(query_param_is_missing("tab"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(4)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let got = AiCenterApi::new(&targets[0].client)
        .get_insights(
            InsightArea::Compliance,
            None,
            None,
            &InsightFilters::default(),
        )
        .await
        .expect("insights should succeed");
    assert_eq!(got, body);
    for output in [OutputFormat::Json, OutputFormat::Toon, OutputFormat::Text] {
        run_insights(
            &targets,
            Some(InsightArea::Compliance),
            None,
            None,
            &InsightFilters::default(),
            output,
        )
        .await
        .expect("insights should succeed");
    }
}

#[tokio::test]
async fn insights_sends_dashboard_and_tab() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/code-agents")))
        .and(query_param("dashboard", "INSIGHT_DASHBOARD_CURSOR"))
        .and(query_param("tab", "INSIGHT_TAB_COST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(insights_body("cursor.unusedSeats")))
        .expect(3)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/code-agents")))
        .and(query_param("dashboard", "INSIGHT_DASHBOARD_KIRO"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(2)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    for output in [OutputFormat::Json, OutputFormat::Toon, OutputFormat::Text] {
        run_insights(
            &targets,
            Some(InsightArea::CodeAgents),
            Some(InsightDashboard::Cursor),
            Some(InsightTab::Cost),
            &InsightFilters::default(),
            output,
        )
        .await
        .expect("insights should succeed");
    }
    let got = AiCenterApi::new(&targets[0].client)
        .get_insights(
            InsightArea::CodeAgents,
            Some(InsightDashboard::Kiro),
            None,
            &InsightFilters::default(),
        )
        .await
        .expect("a never-computed dashboard should succeed");
    assert_eq!(got, json!({}));
    run_insights(
        &targets,
        Some(InsightArea::CodeAgents),
        Some(InsightDashboard::Kiro),
        None,
        &InsightFilters::default(),
        OutputFormat::Text,
    )
    .await
    .expect("a never-computed dashboard should render");
}

#[tokio::test]
async fn insights_surfaces_api_errors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/ai-apps")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": "INVALID_ARGUMENT",
            "message": "INSIGHT_DASHBOARD_CURSOR is not served by this method"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/ai-spm")))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let err = AiCenterApi::new(&targets[0].client)
        .get_insights(
            InsightArea::AiApps,
            Some(InsightDashboard::Cursor),
            None,
            &InsightFilters::default(),
        )
        .await
        .expect_err("HTTP 400 must fail");
    assert!(
        format!("{err:#}").contains("INSIGHT_DASHBOARD_CURSOR is not served"),
        "{err:#}"
    );
    let err = run_insights(
        &targets,
        Some(InsightArea::AiSpm),
        None,
        None,
        &InsightFilters::default(),
        OutputFormat::Json,
    )
    .await
    .expect_err("HTTP 403 must fail");
    assert!(format!("{err:#}").contains("`ai-spm:Read`"), "{err:#}");
}

#[tokio::test]
async fn insights_derives_or_checks_the_area() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/code-agents")))
        .and(query_param("dashboard", "INSIGHT_DASHBOARD_CURSOR"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_insights(
        &targets,
        None,
        Some(InsightDashboard::Cursor),
        None,
        &InsightFilters::default(),
        OutputFormat::Json,
    )
    .await
    .expect("the area comes from the dashboard");
    let err = run_insights(
        &targets,
        Some(InsightArea::AiApps),
        Some(InsightDashboard::Cursor),
        None,
        &InsightFilters::default(),
        OutputFormat::Json,
    )
    .await
    .expect_err("another area's dashboard must be refused before the request");
    assert!(
        format!("{err:#}").contains("dashboard cursor is in area code-agents, not ai-apps"),
        "{err:#}"
    );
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
                { "product": "CURSOR", "integration_types": ["VENDOR_TEAM_API"] }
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

#[tokio::test]
async fn applications_list_forwards_evaluation_types() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .and(query_param("evaluationTypes", "SQL_READ_ONLY"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aiApplications": [] })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_applications_list(
        &targets,
        None,
        None,
        &[PrebuiltEvaluationType::SqlReadOnly],
        OutputFormat::Json,
    )
    .await
    .expect("applications list by evaluation type should succeed");
}

#[test]
fn evaluation_type_values_are_the_api_enum() {
    let prebuilt: Vec<String> = PrebuiltEvaluationType::value_variants()
        .iter()
        .map(api_name)
        .collect();
    assert_eq!(prebuilt.len(), 18);
    assert!(prebuilt.contains(&"HALLUCINATION_CONTEXT_ADHERENCE".to_string()));
    assert!(PrebuiltEvaluationType::from_str("CUSTOM_EVALUATION", false).is_err());
    assert!(PrebuiltEvaluationType::from_str("pii", false).is_err());

    let all: Vec<String> = EvaluationType::value_variants()
        .iter()
        .map(api_name)
        .collect();
    assert_eq!(all.len(), 19);
    assert_eq!(all.last().map(String::as_str), Some("CUSTOM_EVALUATION"));
    assert_eq!(
        EvaluationType::from_str("CUSTOM_EVALUATION", false),
        Ok(EvaluationType::CustomEvaluation)
    );
}

// ── Reads page through everything ───────────────────────────────────

async fn mount_page(server: &MockServer, route: &str, key: &str, offset: &str, ids: Vec<usize>) {
    let items: Vec<_> = ids
        .iter()
        .map(|i| json!({ "id": format!("i-{i}") }))
        .collect();
    Mock::given(method("GET"))
        .and(path(format!("{AI}/{route}")))
        .and(query_param("pageSize", "1000"))
        .and(query_param("pageOffset", offset))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ key: items })))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn lists_read_every_page_by_default() {
    let server = MockServer::start().await;
    for (route, key) in [
        ("applications/v3", "aiApplications"),
        ("evaluations/v3", "aiEvaluations"),
    ] {
        mount_page(&server, route, key, "0", (0..1000).collect()).await;
        mount_page(&server, route, key, "1000", vec![999, 1000]).await;
    }

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_applications_list(&targets, None, None, &[], OutputFormat::Json)
        .await
        .expect("applications list should read both pages");
    let pii = Some(EvaluationType::Prebuilt(PrebuiltEvaluationType::Pii));
    run_evaluations_list(&targets, None, None, pii, None, None, OutputFormat::Json)
        .await
        .expect("evaluations list should read both pages");
}

#[tokio::test]
async fn a_requested_page_is_one_call() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3")))
        .and(query_param("pageSize", "2"))
        .and(query_param("pageOffset", "4"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiApplications": [{ "id": "a" }, { "id": "b" }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_applications_list(&targets, Some(2), Some(4), &[], OutputFormat::Json)
        .await
        .expect("one page should succeed");
}

// ── Write guards ────────────────────────────────────────────────────

#[tokio::test]
async fn evaluation_guard_checks_the_app_and_the_type() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/evaluations/v3/e-1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiEvaluation": {
                "id": "e-1", "application": "checkout", "subsystem": "api",
                "config": { "sqlReadOnly": {} }
            }
        })))
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let app = Some(("checkout", "api"));
    check_evaluation_target(&targets, "e-1", app, Some("SQL_READ_ONLY"))
        .await
        .expect("the target matches");
    for (app, kind) in [(Some(("checkout", "web")), None), (app, Some("toxicity"))] {
        let error = check_evaluation_target(&targets, "e-1", app, kind)
            .await
            .expect_err("another target must be refused");
        assert!(error.to_string().contains("nothing was written"), "{error}");
    }
}

#[tokio::test]
async fn policy_guard_checks_the_app_and_the_name() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/applications/v3/a-1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "aiApplication": { "id": "a-1", "application": "checkout", "subsystem": "api" }
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{AI}/custom-evaluations/v3")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [{ "id": "p-1", "name": "Tone" }]
        })))
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let app = |sub| Some(("a-1", ("checkout", sub)));
    check_policy_target(&targets, "p-1", Some("Tone"), app("api"))
        .await
        .expect("the target matches");
    for (policy, name, app) in [
        ("p-1", "Tone", app("web")),
        ("p-1", "Other", None),
        ("p-2", "Tone", None),
    ] {
        let error = check_policy_target(&targets, policy, Some(name), app)
            .await
            .expect_err("another target must be refused");
        assert!(error.to_string().contains("nothing was written"), "{error}");
    }
}

#[tokio::test]
async fn no_guard_makes_no_call() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];
    check_evaluation_target(&targets, "e-1", None, None)
        .await
        .expect("no guard is no check");
    check_policy_target(&targets, "p-1", None, None)
        .await
        .expect("no guard is no check");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn evaluations_create_accepts_the_skill_spelling_and_enables_by_default() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("{AI}/evaluations/v3")))
        .and(body_json(json!({ "target": "PROMPT", "isEnabled": true })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "e-1" })))
        .expect(2)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    for (tag, body) in [
        ("create-default", json!({ "target": "PROMPT" })),
        (
            "create-snake",
            json!({ "target": "PROMPT", "is_enabled": true }),
        ),
    ] {
        let file = pricing_file(tag, body);
        let result =
            run_evaluations_create(&targets, file.to_str().unwrap(), OutputFormat::Json).await;
        let _ = std::fs::remove_file(&file);
        result.expect("evaluations create should succeed");
    }
}

// ── Code Agents summary ─────────────────────────────────────────────

#[tokio::test]
async fn code_agents_summary_reads_at_the_window_end_and_renders() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PROMQL))
        .and(query_param(
            "query",
            "sum(sum_over_time(cursor_event_cost_usd[86400s]))",
        ))
        .and(query_param("time", "1762041600"))
        .respond_with(vector(json!([{ "metric": {}, "value": [1, "2.5"] }])))
        .with_priority(1)
        .expect(3)
        .mount(&server)
        .await;
    mount_empty_probes(&server).await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    for output in [OutputFormat::Json, OutputFormat::Toon, OutputFormat::Text] {
        run_code_agents_summary(
            &targets,
            "2025-11-01T00:00:00Z",
            "2025-11-02T00:00:00Z",
            5,
            true,
            output,
        )
        .await
        .expect("the summary should succeed");
    }
}

#[tokio::test]
async fn code_agents_summary_rejects_a_bad_window_before_any_call() {
    let server = MockServer::start().await;
    let targets = vec![common::test_target("test-profile", &server.uri())];
    for (first, last, top) in [
        ("2025-11-02T00:00:00Z", "2025-11-01T00:00:00Z", 10),
        ("2025-01-01T00:00:00Z", "2025-11-01T00:00:00Z", 10),
        ("2025-11-01T00:00:00Z", "2025-11-02T00:00:00Z", 201),
    ] {
        run_code_agents_summary(&targets, first, last, top, true, OutputFormat::Json)
            .await
            .expect_err("a bad window must fail");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn code_agents_summary_fails_when_nothing_is_readable() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(PROMQL))
        .respond_with(ResponseTemplate::new(401).set_body_string("nope"))
        .mount(&server)
        .await;
    let targets = vec![common::test_target("test-profile", &server.uri())];
    run_code_agents_summary(
        &targets,
        "2025-11-01T00:00:00Z",
        "2025-11-02T00:00:00Z",
        5,
        true,
        OutputFormat::Json,
    )
    .await
    .expect_err("a bad key must not look like empty data");
}

#[tokio::test]
async fn insights_sends_filters_and_refuses_them_on_another_area() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{INSIGHTS}/ai-app-drilldown")))
        .and(query_param("includeAll", "true"))
        .and(query_param("application", "prod"))
        .and(query_param("subsystem", "advisor"))
        .and(query_param("limit", "20"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "insights": [{
                "ruleId": "app.topErrors",
                "output": { "items": [{ "application": "prod" }], "itemsTotal": 616 }
            }]
        })))
        .expect(2)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let filters = InsightFilters {
        include_all: true,
        application: Some("prod".to_string()),
        subsystem: Some("advisor".to_string()),
        server: None,
        limit: Some(20),
    };
    for output in [OutputFormat::Json, OutputFormat::Text] {
        run_insights(
            &targets,
            Some(InsightArea::AiAppDrilldown),
            None,
            None,
            &filters,
            output,
        )
        .await
        .expect("insights should succeed");
    }
    let err = run_insights(
        &targets,
        Some(InsightArea::CodeAgents),
        None,
        None,
        &filters,
        OutputFormat::Json,
    )
    .await
    .expect_err("--application on another area must be refused before the request");
    assert!(
        format!("{err:#}").contains("--application is only for --area ai-app-drilldown"),
        "{err:#}"
    );
}
