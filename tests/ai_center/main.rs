#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::ai_center::api::AiCenterApi;
use coralogix_cli::commands::ai_center::insights::{InsightArea, InsightDashboard, InsightTab};
use coralogix_cli::commands::ai_center::{
    run_add_policy, run_applications_get, run_applications_list, run_coverage,
    run_custom_evaluations_for_application, run_custom_evaluations_list, run_evaluations_delete,
    run_evaluations_list, run_insights, run_model_pricing_get, run_model_pricing_remove,
    run_model_pricing_update, run_remove_policy,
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
        .get_insights(InsightArea::Compliance, None, None)
        .await
        .expect("insights should succeed");
    assert_eq!(got, body);
    for output in [OutputFormat::Json, OutputFormat::Toon, OutputFormat::Text] {
        run_insights(&targets, InsightArea::Compliance, None, None, output)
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
            InsightArea::CodeAgents,
            Some(InsightDashboard::Cursor),
            Some(InsightTab::Cost),
            output,
        )
        .await
        .expect("insights should succeed");
    }
    let got = AiCenterApi::new(&targets[0].client)
        .get_insights(InsightArea::CodeAgents, Some(InsightDashboard::Kiro), None)
        .await
        .expect("a never-computed dashboard should succeed");
    assert_eq!(got, json!({}));
    run_insights(
        &targets,
        InsightArea::CodeAgents,
        Some(InsightDashboard::Kiro),
        None,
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
    let err = run_insights(
        &targets,
        InsightArea::AiApps,
        Some(InsightDashboard::Cursor),
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("HTTP 400 must fail");
    assert!(
        format!("{err:#}").contains("INSIGHT_DASHBOARD_CURSOR is not served"),
        "{err:#}"
    );
    let err = run_insights(&targets, InsightArea::AiSpm, None, None, OutputFormat::Json)
        .await
        .expect_err("HTTP 403 must fail");
    assert!(format!("{err:#}").contains("`ai-spm:Read`"), "{err:#}");
}
