#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::api_keys::{run_ensure, run_list, run_send_data_keys, EnsureOptions};
use coralogix_cli::config::OutputFormat;

#[tokio::test]
async fn list_api_keys_from_mock() {
    let server = MockServer::start().await;

    let body = json!({
        "keys": [
            { "id": "key-001", "name": "My Key", "owner": { "userId": "u1" }, "active": true, "hashed": true }
        ]
    });

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3/list/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    // Mirror the real API: any single-segment suffix is parsed as a key ID, so a
    // regression back to `/list` gets the 400 users saw instead of a bare 404.
    Mock::given(method("GET"))
        .and(path_regex(r"^/mgmt/openapi/5/aaa/api-keys/v3/[^/]+$"))
        .respond_with(ResponseTemplate::new(400).set_body_json(
            json!({ "code": 400, "message": "Bad Request: key_id invalid character" }),
        ))
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_list(&[target], OutputFormat::Json)
        .await
        .expect("run_list should succeed");
}

fn send_data_preset_key(id: &str) -> serde_json::Value {
    json!({
        "id": id,
        "name": id,
        "owner": { "teamId": 1 },
        "active": true,
        "hashed": true,
        "keyPermissions": {
            "presets": [{ "name": "SendData", "permissions": ["logs.data-ingress:SendData"] }],
            "permissions": []
        }
    })
}

#[tokio::test]
async fn list_send_data_keys_merges_legacy_and_preset_keys() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/send-data-keys/v3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"keys": []})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3/list/all"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "keys": [send_data_preset_key("sd-001")] })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_send_data_keys(&[target], OutputFormat::Json)
        .await
        .expect("run_send_data_keys should succeed");
}

#[tokio::test]
async fn list_send_data_keys_survives_one_source_failing() {
    let server = MockServer::start().await;

    // A role without DATA-INGEST-API-KEYS:READCONFIG can't read the legacy
    // endpoint but may still list keys.
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/send-data-keys/v3"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3/list/all"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "keys": [send_data_preset_key("sd-001")] })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_send_data_keys(&[target], OutputFormat::Json)
        .await
        .expect("a failing legacy endpoint should not fail the command");
}

#[tokio::test]
async fn list_send_data_keys_fails_when_both_sources_fail() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})))
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    assert!(run_send_data_keys(&[target], OutputFormat::Json)
        .await
        .is_err());
}

#[tokio::test]
async fn admin_set_status_posts_per_key_updates() {
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3/all/status"))
        .and(body_json(json!({
            "updates": [
                { "keyId": "key-1", "active": false },
                { "keyId": "key-2", "active": false }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    coralogix_cli::commands::api_keys::run_admin_set_status(
        &targets,
        &["key-1".to_string(), "key-2".to_string()],
        false,
    )
    .await
    .expect("run_admin_set_status should succeed");
}

fn ensure_list_body(keys: serde_json::Value) -> serde_json::Value {
    json!({ "keys": keys })
}

fn named_send_data_key(name: &str, active: bool) -> serde_json::Value {
    json!({
        "id": format!("id-{name}"),
        "name": name,
        "owner": { "teamId": 42 },
        "active": active,
        "hashed": false,
        "value": "cxtp_secret",
        "keyPermissions": {
            "presets": [{ "name": "SendData", "permissions": ["logs.data-ingress:SendData"] }],
            "permissions": []
        }
    })
}

/// A fresh path in the system temp dir, unique per test.
fn temp_key_file() -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("cx_ensure_key_{}_{n}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

fn ensure_opts<'a>(
    presets: &'a [String],
    value_file: Option<&'a std::path::Path>,
    yes: bool,
) -> EnsureOptions<'a> {
    EnsureOptions {
        name: "claude-code",
        presets,
        show_value: false,
        value_file,
        yes,
        agent_mode: true,
    }
}

async fn mount_list(server: &MockServer, keys: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3/list/all"))
        .respond_with(ResponseTemplate::new(200).set_body_json(ensure_list_body(keys)))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_no_create(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(server)
        .await;
}

#[tokio::test]
async fn ensure_reuses_existing_key_without_confirmation() {
    let server = MockServer::start().await;
    mount_list(&server, json!([named_send_data_key("claude-code", true)])).await;
    mount_no_create(&server).await;

    let file = temp_key_file();
    let presets = vec!["SendData".to_string()];
    let target = common::test_target("test-profile", &server.uri());
    run_ensure(
        &[target],
        ensure_opts(&presets, Some(&file), false),
        OutputFormat::Json,
    )
    .await
    .expect("reuse needs no --yes");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "cxtp_secret");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let _ = std::fs::remove_file(&file);
}

#[tokio::test]
async fn ensure_creates_missing_key_with_team_owner_and_presets() {
    let server = MockServer::start().await;
    mount_list(&server, json!([named_send_data_key("other", true)])).await;
    Mock::given(method("GET"))
        .and(path("/identity/whoami"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "team_id": 42 })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/aaa/api-keys/v3"))
        .and(wiremock::matchers::body_json(json!({
            "name": "claude-code",
            "owner": { "teamId": 42 },
            "keyPermissions": { "presets": ["SendData"], "permissions": [] },
            "hashed": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "keyId": "new-id", "name": "claude-code", "value": "cxtp_new" }),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let file = temp_key_file();
    let presets = vec!["SendData".to_string()];
    let target = common::test_target("test-profile", &server.uri());
    run_ensure(
        &[target],
        ensure_opts(&presets, Some(&file), true),
        OutputFormat::Json,
    )
    .await
    .expect("create should succeed");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "cxtp_new");
    let _ = std::fs::remove_file(&file);
}

#[tokio::test]
async fn ensure_asks_for_confirmation_before_creating() {
    let server = MockServer::start().await;
    mount_list(&server, json!([])).await;
    mount_no_create(&server).await;

    let presets = vec!["SendData".to_string()];
    let target = common::test_target("test-profile", &server.uri());
    let err = run_ensure(
        &[target],
        ensure_opts(&presets, None, false),
        OutputFormat::Json,
    )
    .await
    .expect_err("agent mode without --yes must stop before creating");
    assert!(
        err.to_string().contains("requires user confirmation"),
        "{err}"
    );
}

#[tokio::test]
async fn ensure_refuses_an_unusable_key_with_the_same_name() {
    let server = MockServer::start().await;
    mount_list(&server, json!([named_send_data_key("claude-code", false)])).await;
    mount_no_create(&server).await;

    let presets = vec!["SendData".to_string()];
    let target = common::test_target("test-profile", &server.uri());
    let err = run_ensure(
        &[target],
        ensure_opts(&presets, None, true),
        OutputFormat::Json,
    )
    .await
    .expect_err("an inactive key with the same name must not be reused or duplicated");
    assert!(err.to_string().contains("not active"), "{err}");
}
