#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::configuration_groups;
use coralogix_cli::config::OutputFormat;

const BASE: &str = "/mgmt/openapi/5/fleet-management/configuration-groups/v1";

fn write_json_file(value: &serde_json::Value) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("cx-cli-group-{}.json", uuid::Uuid::new_v4()));
    std::fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    path
}

#[tokio::test]
async fn list_configuration_groups_forwards_pagination_and_archived_filter() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(BASE))
        .and(query_param("include_archived", "true"))
        .and(query_param("page_size", "25"))
        .and(query_param("page_token", "opaque cursor"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "groups": [{"id": "group-1", "family": {"active": false}}],
            "nextPageToken": "next cursor"
        })))
        .expect(1)
        .mount(&server)
        .await;

    configuration_groups::run_list(
        &[common::test_target("test-profile", &server.uri())],
        true,
        Some(25),
        Some("opaque cursor"),
        OutputFormat::Json,
    )
    .await
    .expect("list should succeed");
}

#[tokio::test]
async fn get_configuration_group_can_include_archived_resource() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{BASE}/group-1")))
        .and(query_param("include_archived", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "group-1",
            "family": {"active": false, "raw": {"remoteConfigurations": []}}
        })))
        .expect(1)
        .mount(&server)
        .await;

    configuration_groups::run_get(
        &[common::test_target("test-profile", &server.uri())],
        "group-1",
        true,
        OutputFormat::Json,
    )
    .await
    .expect("get should succeed");
}

#[tokio::test]
async fn create_configuration_group_posts_complete_body() {
    let server = MockServer::start().await;
    let body = json!({
        "name": "Production",
        "family": {
            "active": false,
            "raw": {"remoteConfigurations": [{"name": "host", "rawConfiguration": "receivers: {}"}]}
        }
    });
    let file = write_json_file(&body);

    Mock::given(method("POST"))
        .and(path(BASE))
        .and(body_json(body.clone()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "group-1"})))
        .expect(1)
        .mount(&server)
        .await;

    configuration_groups::run_create(
        &[common::test_target("test-profile", &server.uri())],
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect("create should succeed");
    std::fs::remove_file(file).unwrap();
}

#[tokio::test]
async fn update_configuration_group_uses_patch_and_archive_uses_post() {
    let server = MockServer::start().await;
    let body = json!({"description": "Updated"});
    let file = write_json_file(&body);

    Mock::given(method("PATCH"))
        .and(path(format!("{BASE}/group-1")))
        .and(query_param("update_mask", "description"))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "group-1"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{BASE}/group-1/archive")))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    configuration_groups::run_update(
        std::slice::from_ref(&target),
        "group-1",
        "description",
        file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect("update should succeed");
    std::fs::remove_file(file).unwrap();
    configuration_groups::run_archive(&[target], "group-1")
        .await
        .expect("archive should succeed");
}

fn preset_group() -> serde_json::Value {
    json!({
        "name": "Production",
        "family": {
            "active": true,
            "preset": {
                "chartName": "CHART_NAME_OTEL_INTEGRATION",
                "chartVersion": "0.0.289",
                "observabilityFeatures": "{\"logs\":{\"enabled\":true}}",
                "agentSelectorOverride": {"cx.cluster.name": "eu2"}
            },
            "upgrade": {"batched": {"stepPercent": 25}}
        }
    })
}

#[tokio::test]
async fn upgrade_and_selector_override_reach_create_and_update_unchanged() {
    let server = MockServer::start().await;
    let create = preset_group();
    // An empty map restores the generated selector, so it must not be dropped.
    let update =
        json!({"family": {"preset": {"agentSelectorOverride": {}}, "upgrade": {"simple": {}}}});
    let create_file = write_json_file(&create);
    let update_file = write_json_file(&update);
    let mask = "family.preset.agentSelectorOverride,family.upgrade";

    Mock::given(method("POST"))
        .and(path(BASE))
        .and(body_json(create))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "group-1"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{BASE}/group-1")))
        .and(query_param("update_mask", mask))
        .and(body_json(update))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": "group-1"})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    configuration_groups::run_create(
        std::slice::from_ref(&target),
        create_file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect("create should succeed");
    configuration_groups::run_update(
        &[target],
        "group-1",
        mask,
        update_file.to_str().unwrap(),
        OutputFormat::Json,
    )
    .await
    .expect("update should succeed");
    std::fs::remove_file(create_file).unwrap();
    std::fs::remove_file(update_file).unwrap();
}

/// Runs the real binary, because the in-process runners print to the test's own stdout.
fn cx_text(server_uri: &str, args: &[&str]) -> String {
    let home = std::env::temp_dir().join(format!("cx-cli-group-home-{}", uuid::Uuid::new_v4()));
    let profiles = home.join(".cx").join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("mock.toml"),
        format!("auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"test-key\"\nregion = \"{server_uri}\"\n"),
    )
    .unwrap();
    let output = assert_cmd::Command::cargo_bin("cx")
        .unwrap()
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CX_HOME", &home)
        .env("NO_COLOR", "1")
        .env_remove("CX_API_KEY")
        .env_remove("CX_REGION")
        .env_remove("CX_PROFILE")
        .args(["--profile", "mock", "-o", "text", "configuration-groups"])
        .args(args)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test]
async fn text_output_shows_agent_counts_and_selector_override() {
    let server = MockServer::start().await;
    let mut group = preset_group();
    group["id"] = json!("group-1");
    group["family"]["agentStatusCounts"] =
        json!({"applying": "3", "failed": "1", "applied": "46", "unmanaged": "0"});
    Mock::given(method("GET"))
        .and(path(format!("{BASE}/group-1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(&group))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(BASE))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"groups": [group]})))
        .mount(&server)
        .await;

    let uri = server.uri();
    let (get, list) = tokio::task::spawn_blocking(move || {
        (cx_text(&uri, &["get", "group-1"]), cx_text(&uri, &["list"]))
    })
    .await
    .unwrap();
    for want in [
        "Agents: 46 applied, 3 applying, 1 failed\n",
        "Upgrade: batched, 25% per batch\n",
        "Agent selector override: cx.cluster.name=eu2\n",
        "\"agentStatusCounts\"",
    ] {
        assert!(get.contains(want), "get has no {want:?}: {get}");
    }
    assert!(list.contains("46 applied, 3 applying, 1 failed"), "{list}");
}
