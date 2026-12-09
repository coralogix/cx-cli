#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use clap::ValueEnum;
use coralogix_cli::commands::ai_center::{
    api_name, run_add_policy, run_applications_get, run_applications_list, run_coverage,
    run_evaluations_delete, run_evaluations_list, run_model_pricing_get, run_model_pricing_set,
    run_remove_policy, EvaluationType, PrebuiltEvaluationType,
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
