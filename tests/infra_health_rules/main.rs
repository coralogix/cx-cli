#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::infra::health_rules::ResourceTypeSelector;
use coralogix_cli::commands::infra::health_rules::{
    run_create, run_delete, run_get, run_list, run_policies, run_set_enabled, run_update,
};
use coralogix_cli::config::OutputFormat;

const RULES: &str = "/mgmt/openapi/5/infrastructure/health-rules/v1";
const POLICIES: &str = "/mgmt/openapi/5/infrastructure/health-policies/v1";
const ENABLEMENT: &str = "/mgmt/api/infrastructure/enablement/v1";
const TYPES: &str = "/mgmt/api/infrastructure/resources/v1/types";
const DEPLOYMENTS: &str = "k8s_cluster_name:k8s_deployment_name:k8s_namespace_name";
const RULE_ID: &str = "0193c2a4-5b6c-7d8e-9f01-23456789abcd";

/// A mock server whose team has infrastructure monitoring enabled or not.
async fn server_with_enablement(enabled: bool) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(ENABLEMENT))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "enabled": enabled })))
        .mount(&server)
        .await;
    server
}

fn write_json_file(value: &serde_json::Value) -> std::path::PathBuf {
    let path =
        std::env::temp_dir().join(format!("cx-cli-health-rule-{}.json", uuid::Uuid::new_v4()));
    std::fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    path
}

/// The body of `rule()` that a create or an update may send: no field that
/// only the server sets.
fn writable_rule() -> serde_json::Value {
    json!({
        "name": "Production deployments",
        "resourceType": DEPLOYMENTS,
        "enabled": true,
        "ruleScope": {
            "filters": [{
                "source": "SCOPE_FILTER_SOURCE_ATTRIBUTE",
                "key": "k8s_cluster_name",
                "value": "prod-",
                "operator": "SCOPE_FILTER_OPERATOR_PREFIX"
            }],
            "excluded": []
        },
        "labels": { "team": "platform" },
        "caseGroupByKeys": [],
        "caseAutoResolveDisabled": false,
        "policies": [{
            "builtinPolicyId": "0193c2a4-5b6c-7d8e-9f01-23456789ab01",
            "policyCustomization": { "semanticKey": "cpu_utilization_threshold", "value": 0.9 }
        }]
    })
}

fn rule() -> serde_json::Value {
    json!({
        "id": RULE_ID,
        "name": "Production deployments",
        "resourceType": DEPLOYMENTS,
        "enabled": true,
        "createdAt": "2026-12-01T10:00:00Z",
        "updatedAt": "2026-12-01T10:00:00Z",
        "createdBy": "jane@example.com",
        "modifiedBy": "jane@example.com",
        "ruleScope": {
            "filters": [{
                "source": "SCOPE_FILTER_SOURCE_ATTRIBUTE",
                "key": "k8s_cluster_name",
                "value": "prod-",
                "operator": "SCOPE_FILTER_OPERATOR_PREFIX"
            }],
            "excluded": []
        },
        "labels": { "team": "platform" },
        "caseGroupByKeys": [],
        "caseAutoResolveDisabled": false,
        "policies": [{
            "builtinPolicyId": "0193c2a4-5b6c-7d8e-9f01-23456789ab01",
            "policyId": "0193c2a4-5b6c-7d8e-9f01-23456789ab02",
            "policyCustomization": { "semanticKey": "cpu_utilization_threshold", "value": 0.9 }
        }]
    })
}

#[tokio::test]
async fn list_forwards_the_resource_type_and_pagination() {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(RULES))
        .and(query_param("resource_type", DEPLOYMENTS))
        .and(query_param("page_size", "25"))
        .and(query_param("page_token", "opaque cursor"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "rules": [rule()],
            "nextPageToken": "next cursor"
        })))
        .expect(1)
        .mount(&server)
        .await;

    run_list(
        &[common::test_target("test-profile", &server.uri())],
        &ResourceTypeSelector::Exact(DEPLOYMENTS.to_string()),
        Some(25),
        Some("opaque cursor"),
        OutputFormat::Json,
    )
    .await
    .expect("list should succeed");
}

#[tokio::test]
async fn list_without_options_sends_no_query() {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(RULES))
        .and(query_param_is_missing("resource_type"))
        .and(query_param_is_missing("page_size"))
        .and(query_param_is_missing("page_token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "rules": [], "nextPageToken": "" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    run_list(
        &[common::test_target("test-profile", &server.uri())],
        &ResourceTypeSelector::All,
        None,
        None,
        OutputFormat::Text,
    )
    .await
    .expect("list should succeed");
}

#[tokio::test]
async fn list_merges_profiles_and_rejects_a_page_token_for_several() {
    let first = server_with_enablement(true).await;
    let second = server_with_enablement(true).await;
    for server in [&first, &second] {
        Mock::given(method("GET"))
            .and(path(RULES))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "rules": [rule()], "nextPageToken": "" })),
            )
            .expect(1)
            .mount(server)
            .await;
    }
    let targets = [
        common::test_target("first", &first.uri()),
        common::test_target("second", &second.uri()),
    ];

    run_list(
        &targets,
        &ResourceTypeSelector::All,
        None,
        None,
        OutputFormat::Toon,
    )
    .await
    .expect("list should succeed");

    let error = run_list(
        &targets,
        &ResourceTypeSelector::All,
        None,
        Some("token"),
        OutputFormat::Json,
    )
    .await
    .expect_err("a page token belongs to one profile");
    assert!(error.to_string().contains("profile-specific"), "{error}");
}

#[tokio::test]
async fn list_stops_when_infrastructure_monitoring_is_disabled() {
    let server = server_with_enablement(false).await;
    Mock::given(method("GET"))
        .and(path(RULES))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "rules": [] })))
        .expect(0)
        .mount(&server)
        .await;

    let error = run_list(
        &[common::test_target("test-profile", &server.uri())],
        &ResourceTypeSelector::All,
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect_err("a disabled team should fail");
    assert!(
        format!("{error:#}").contains("not enabled for this team"),
        "{error:#}"
    );
}

#[tokio::test]
async fn get_reads_the_rule_by_id() {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(format!("{RULES}/{RULE_ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
        .expect(2)
        .mount(&server)
        .await;

    for output in [OutputFormat::Json, OutputFormat::Text] {
        run_get(
            &[common::test_target("test-profile", &server.uri())],
            RULE_ID,
            output,
        )
        .await
        .expect("get should succeed");
    }
}

#[tokio::test]
async fn get_reports_a_missing_rule() {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(format!("{RULES}/{RULE_ID}")))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "code": 5, "message": "health rule not found" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    run_get(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
        OutputFormat::Json,
    )
    .await
    .expect_err("a missing rule should fail");
}

#[tokio::test]
async fn policies_forwards_the_resource_type() {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(POLICIES))
        .and(query_param("resource_type", DEPLOYMENTS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "policies": [{
                "id": "0193c2a4-5b6c-7d8e-9f01-23456789ab01",
                "resourceType": DEPLOYMENTS,
                "name": "Pod CPU utilization high",
                "enabled": true,
                "threshold": 0.8,
                "semanticKey": "cpu_utilization_threshold",
                "thresholdUnit": "THRESHOLD_UNIT_RATIO"
            }]
        })))
        .expect(1)
        .mount(&server)
        .await;

    run_policies(
        &[common::test_target("test-profile", &server.uri())],
        &ResourceTypeSelector::Exact(DEPLOYMENTS.to_string()),
        OutputFormat::Text,
    )
    .await
    .expect("policies should succeed");
}

/// A mock server with infrastructure monitoring on and these resource types.
async fn server_with_types(types: serde_json::Value) -> MockServer {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(TYPES))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "resourceTypes": types })))
        .mount(&server)
        .await;
    server
}

fn resource_types() -> serde_json::Value {
    json!([
        { "categoryType": { "category": "Hosts", "type": "EC2_Instances" }, "resourceType": "host_id", "label": "[Hosts] EC2_Instances" },
        { "categoryType": { "category": "Hosts", "type": "Azure_VMs" }, "resourceType": "host_id", "label": "[Hosts] Azure_VMs" },
        { "categoryType": { "category": "Kubernetes", "type": "Pods" }, "resourceType": "k8s_cluster_name:k8s_namespace_name:k8s_pod_name", "label": "[Kubernetes] Pods" },
        { "categoryType": { "category": "Kubernetes", "type": "Deployments" }, "resourceType": DEPLOYMENTS, "label": "[Kubernetes] Deployments" }
    ])
}

fn category_type(category: &str, type_name: Option<&str>) -> ResourceTypeSelector {
    ResourceTypeSelector::CategoryType {
        category: category.to_string(),
        type_name: type_name.map(str::to_string),
    }
}

#[tokio::test]
async fn list_sends_the_resource_type_of_a_category_and_type() {
    let server = server_with_types(resource_types()).await;
    Mock::given(method("GET"))
        .and(path(RULES))
        .and(query_param("resource_type", DEPLOYMENTS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "rules": [rule()] })))
        .expect(1)
        .mount(&server)
        .await;

    run_list(
        &[common::test_target("test-profile", &server.uri())],
        &category_type("Kubernetes", Some("Deployments")),
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("list should succeed");
}

#[tokio::test]
async fn policies_take_a_category_alone_when_it_has_one_resource_type() {
    let server = server_with_types(resource_types()).await;
    Mock::given(method("GET"))
        .and(path(POLICIES))
        .and(query_param("resource_type", "host_id"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "policies": [] })))
        .expect(1)
        .mount(&server)
        .await;

    run_policies(
        &[common::test_target("test-profile", &server.uri())],
        &category_type("Hosts", None),
        OutputFormat::Json,
    )
    .await
    .expect("policies should succeed");
}

#[tokio::test]
async fn list_stops_before_the_rules_call_for_an_unknown_or_ambiguous_category() {
    let server = server_with_types(resource_types()).await;
    Mock::given(method("GET"))
        .and(path(RULES))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "rules": [] })))
        .expect(0)
        .mount(&server)
        .await;
    let targets = [common::test_target("test-profile", &server.uri())];

    for selector in [
        category_type("Kubernetes", None),
        category_type("Kubernetes", Some("Deploymnts")),
    ] {
        run_list(&targets, &selector, None, None, OutputFormat::Json)
            .await
            .expect_err("the category and type should be refused");
    }
}

#[tokio::test]
async fn policies_without_a_resource_type_lists_all() {
    let server = server_with_enablement(true).await;
    Mock::given(method("GET"))
        .and(path(POLICIES))
        .and(query_param_is_missing("resource_type"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "policies": [] })))
        .expect(1)
        .mount(&server)
        .await;

    run_policies(
        &[common::test_target("test-profile", &server.uri())],
        &ResourceTypeSelector::All,
        OutputFormat::Json,
    )
    .await
    .expect("policies should succeed");
}

#[tokio::test]
async fn create_posts_the_file_as_the_rule() {
    let server = server_with_enablement(true).await;
    let file = write_json_file(&writable_rule());
    Mock::given(method("POST"))
        .and(path(RULES))
        .and(body_json(writable_rule()))
        .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
        .expect(1)
        .mount(&server)
        .await;

    run_create(
        &[common::test_target("test-profile", &server.uri())],
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect("create should succeed");
    std::fs::remove_file(file).unwrap();
}

/// The output of `get` is a valid input: the fields only the server sets are
/// removed before the request.
#[tokio::test]
async fn create_removes_the_read_only_fields_of_a_rule_saved_with_get() {
    let server = server_with_enablement(true).await;
    let file = write_json_file(&rule());
    Mock::given(method("POST"))
        .and(path(RULES))
        .and(body_json(writable_rule()))
        .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
        .expect(1)
        .mount(&server)
        .await;

    run_create(
        &[common::test_target("test-profile", &server.uri())],
        file.to_str().unwrap(),
        OutputFormat::Text,
    )
    .await
    .expect("create should succeed");
    std::fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn update_patches_with_the_mask_and_removes_the_read_only_fields() {
    let server = server_with_enablement(true).await;
    let file = write_json_file(&rule());
    Mock::given(method("PATCH"))
        .and(path(format!("{RULES}/{RULE_ID}")))
        .and(query_param("update_mask", "name,ruleScope.filters"))
        .and(body_json(writable_rule()))
        .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
        .expect(1)
        .mount(&server)
        .await;

    run_update(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
        "name,ruleScope.filters",
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect("update should succeed");
    std::fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn update_reports_a_rule_that_changed_since_it_was_read() {
    let server = server_with_enablement(true).await;
    let file = write_json_file(&json!({ "name": "Renamed" }));
    Mock::given(method("PATCH"))
        .and(path(format!("{RULES}/{RULE_ID}")))
        .respond_with(
            ResponseTemplate::new(409)
                .set_body_json(json!({ "code": 10, "message": "The rule changed since it was read: read it again and retry" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    run_update(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
        "name",
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect_err("a conflict should fail");
    std::fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn update_refuses_a_file_that_is_not_an_object() {
    let server = server_with_enablement(true).await;
    let file = write_json_file(&json!([]));
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
        .expect(0)
        .mount(&server)
        .await;

    let error = run_update(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
        "name",
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect_err("an array is not a rule");
    assert!(error.to_string().contains("JSON object"), "{error}");
    std::fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn update_refuses_a_masked_field_missing_from_the_file() {
    let server = server_with_enablement(true).await;
    let file = write_json_file(&json!({ "name": "Renamed", "labels": null }));
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
        .expect(0)
        .mount(&server)
        .await;

    let error = run_update(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
        "name,labels,ruleScope,enabled",
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect_err("a masked field missing from the file would be cleared");
    assert!(
        error
            .to_string()
            .contains("does not hold: ruleScope, enabled."),
        "{error}"
    );
    std::fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn enable_and_disable_patch_only_the_enabled_field() {
    let server = server_with_enablement(true).await;
    for enabled in [true, false] {
        Mock::given(method("PATCH"))
            .and(path(format!("{RULES}/{RULE_ID}")))
            .and(query_param("update_mask", "enabled"))
            .and(body_json(json!({ "enabled": enabled })))
            .respond_with(ResponseTemplate::new(200).set_body_json(rule()))
            .expect(1)
            .mount(&server)
            .await;
    }

    let target = common::test_target("test-profile", &server.uri());
    for enabled in [true, false] {
        run_set_enabled(
            std::slice::from_ref(&target),
            RULE_ID,
            enabled,
            OutputFormat::Json,
        )
        .await
        .expect("enable or disable should succeed");
    }
}

#[tokio::test]
async fn delete_removes_the_rule_by_id() {
    let server = server_with_enablement(true).await;
    Mock::given(method("DELETE"))
        .and(path(format!("{RULES}/{RULE_ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    run_delete(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
    )
    .await
    .expect("delete should succeed");
}

#[tokio::test]
async fn writes_stop_when_infrastructure_monitoring_is_disabled() {
    let server = server_with_enablement(false).await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;

    run_delete(
        &[common::test_target("test-profile", &server.uri())],
        RULE_ID,
    )
    .await
    .expect_err("a disabled team should fail");
}
