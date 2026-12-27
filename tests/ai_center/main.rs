#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::ai_center::api::AiCenterApi;
use coralogix_cli::commands::ai_center::insights::{
    InsightArea, InsightDashboard, InsightFilters, InsightTab,
};
use coralogix_cli::commands::ai_center::{
    run_add_policy, run_applications_get, run_applications_list, run_coverage,
    run_custom_evaluations_for_application, run_custom_evaluations_list, run_evaluations_delete,
    run_evaluations_list, run_insights, run_model_pricing_get, run_model_pricing_set,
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
