#[path = "../common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::connectors::{
    run_entity_subtypes, run_entity_types, run_list, run_recipients, run_types,
};
use coralogix_cli::config::OutputFormat;

#[tokio::test]
async fn list_connectors_from_mock() {
    let server = MockServer::start().await;

    let body = json!({
        "connectors": [
            { "id": "conn-001", "name": "Slack", "type": "CONNECTOR_TYPE_SLACK", "enabled": true }
        ]
    });

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/notifications/notification-center/v1/connectors",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_list(&[target], OutputFormat::Json)
        .await
        .expect("run_list should succeed");
}

#[tokio::test]
async fn get_connector_types_from_mock() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/notifications/notification-center/v1/connectors/types/summaries",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"types": []})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_types(&[target], OutputFormat::Json)
        .await
        .expect("run_types should succeed");
}

#[tokio::test]
async fn entity_types_use_sibling_path() {
    // The live API 404s `.../connectors/entity-types` ("Connector with id
    // entity-types not found"); the listing lives next to the collection.
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/notifications/notification-center/v1/entity-types",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"entityTypes": ["ALERTS", "CASES"]})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_entity_types(&[target], OutputFormat::Json)
        .await
        .expect("run_entity_types should succeed");
}

#[tokio::test]
async fn entity_subtypes_use_entity_subtypes_segment() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/notifications/notification-center/v1/entity-types/ALERTS/entity-subtypes",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"entitySubTypes": ["logsImmediateTriggered", "logsImmediateResolved"]}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_entity_subtypes(&[target], "ALERTS", OutputFormat::Json)
        .await
        .expect("run_entity_subtypes should succeed");
}

/// A throwaway `CX_HOME` whose default profile points at `base_url`.
fn cli_home(base_url: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("cx_connectors_cli_test_{}", std::process::id()));
    let profiles = home.join(".cx").join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    fs::write(
        profiles.join("default.toml"),
        format!("auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"test-key\"\nregion = \"{base_url}\"\n"),
    )
    .unwrap();
    fs::write(
        home.join(".cx").join("config.toml"),
        "default_profile = \"default\"\n",
    )
    .unwrap();
    home
}

fn stdout_of(home: &Path, args: &[&str]) -> String {
    let output = assert_cmd::Command::cargo_bin("cx")
        .expect("cx binary should build")
        .env("CX_HOME", home)
        .env_remove("CX_API_KEY")
        .env_remove("CX_REGION")
        .env_remove("CX_PROFILE")
        .args(args)
        .output()
        .expect("cx must run");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test]
async fn recipients_read_configs_from_one_list_call() {
    let server = MockServer::start().await;

    // The list already carries connectorConfig, so one call per run is enough:
    // no per-connector GET is mocked, and an extra request would fail `expect`.
    let body = json!({
        "connectors": [
            { "id": "e1", "name": "Oncall", "type": "EMAIL", "connectorConfig": { "fields": [
                { "fieldName": "emailAddresses", "value": "[\"oncall@example.com\"]" }
            ]}},
            { "id": "s1", "name": "Ops", "type": "SLACK", "connectorConfig": { "fields": [
                { "fieldName": "integrationId", "value": "i1" },
                { "fieldName": "channel", "value": "ops" },
                { "fieldName": "replyInThread", "value": true }
            ]}},
            { "id": "t1", "name": "Platform", "type": "MICROSOFT_TEAMS", "connectorConfig": { "fields": [
                { "fieldName": "integrationId", "value": "i2" },
                { "fieldName": "teamId", "value": "team-1" },
                { "fieldName": "channelId", "value": "19:abc@thread.tacv2" }
            ]}},
            { "id": "s2", "name": "Dynamic", "type": "SLACK", "connectorConfig": { "fields": [
                { "fieldName": "channel", "value": "{{ alert.channel }}" }
            ]}},
            { "id": "h1", "name": "Hook", "type": "GENERIC_HTTPS", "connectorConfig": { "fields": [
                { "fieldName": "url", "value": "https://example.com" }
            ]}}
        ]
    });

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/notifications/notification-center/v1/connectors",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(3)
        .mount(&server)
        .await;

    // Templated (s2) and non-recipient (h1) connectors are left out.
    let home = cli_home(&server.uri());
    let args = ["notifications", "connectors", "recipients"];
    let rows: Value =
        serde_json::from_str(&stdout_of(&home, &[&args[..], &["-o", "json"]].concat())).unwrap();
    assert_eq!(
        rows,
        json!([
            { "id": "e1", "name": "Oncall", "type": "EMAIL", "emails": ["oncall@example.com"] },
            { "id": "s1", "name": "Ops", "type": "SLACK", "channel": "#ops" },
            { "id": "t1", "name": "Platform", "type": "MICROSOFT_TEAMS", "team_id": "team-1", "channel_id": "19:abc@thread.tacv2" }
        ])
    );

    let text = stdout_of(&home, &args);
    for cell in [
        "oncall@example.com",
        "#ops",
        "channel 19:abc@thread.tacv2 in team team-1",
    ] {
        assert!(text.contains(cell), "missing {cell:?} in:\n{text}");
    }
    assert!(!text.contains("s2") && !text.contains("h1"), "{text}");
    let _ = fs::remove_dir_all(&home);

    let target = common::test_target("test-profile", &server.uri());
    run_recipients(&[target], OutputFormat::Toon)
        .await
        .expect("run_recipients should succeed");
}
