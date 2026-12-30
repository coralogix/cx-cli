mod automations;
#[path = "../common/mod.rs"]
mod common;

mod ask_files;
mod chats;
mod rules;
mod skills;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use assert_cmd::Command as AssertCommand;
use serde_json::{json, Value};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::olly::{run_artifacts_get, run_ask, run_interactions_get};
use coralogix_cli::config::OutputFormat;

// ── CLI-level `--agent-to-agent-mode` flag tests ─────────────────────────────

static CLI_COUNTER: AtomicU32 = AtomicU32::new(0);

fn cli_temp_home() -> PathBuf {
    let id = CLI_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("cx_olly_cli_test_{}_{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cli_write_profile(home: &std::path::Path, base_url: &str) {
    let profiles_dir = home.join(".cx").join("profiles");
    fs::create_dir_all(&profiles_dir).unwrap();
    let content = format!(
        r#"auth = "api_key"
credential_storage = "file"
api_key = "test-key"
region = "{base_url}"
"#
    );
    fs::write(profiles_dir.join("default.toml"), content).unwrap();
    fs::write(
        home.join(".cx").join("config.toml"),
        "default_profile = \"default\"\n",
    )
    .unwrap();
}

fn cx_olly(home: &std::path::Path) -> AssertCommand {
    let mut cmd = AssertCommand::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", home);
    cmd.env_remove("CX_API_KEY");
    cmd.env_remove("CX_REGION");
    cmd.env_remove("CX_PROFILE");
    cmd
}

#[tokio::test]
async fn artifacts_list_honors_http_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/olly/artifacts/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(2))
                .set_body_json(json!([])),
        )
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .args(["--http-timeout", "1", "olly", "artifacts", "list"])
        .output()
        .expect("failed to run cx");

    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("HTTP request timed out"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn ask_uses_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/",
        ))
        .and(body_partial_json(json!({"timeout_seconds": 42})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "COMPLETED",
            "responses": []
        })))
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    cx_olly(&home)
        .args([
            "olly",
            "ask",
            "What alerts fired today?",
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
            "--timeout",
            "42",
        ])
        .assert()
        .success();
}

#[tokio::test]
async fn ask_creates_chat_and_sends_message() {
    let server = MockServer::start().await;

    // Mock chat creation
    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-123",
            "title": "",
            "user_id": "user-456",
            "created_at": "2024-01-01T00:00:00Z",
            "type": "cli"
        })))
        .expect(1)
        .mount(&server)
        .await;

    // Mock send message with blocking response
    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-123/interactions/"))
        .and(header("interaction-source", "cli"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-789",
            "chat_id": "chat-123",
            "status": "COMPLETED",
            "interaction_mode": "AGENTIC",
            "model_choice": "DEFAULT",
            "responses": [
                {
                    "id": "msg-001",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Here are the alerts from today..."}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "What alerts fired today?",
        &[],
        None,
        Some("gpt-5.2"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask should succeed");
}

#[tokio::test]
async fn ask_continues_existing_chat() {
    let server = MockServer::start().await;

    // No chat creation - we're continuing an existing chat
    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/"))
        .and(header("interaction-source", "cli"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-002",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-002",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Following up on your previous question..."}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "Tell me more",
        &[],
        Some("11111111-1111-4111-8111-111111111111"),
        Some("gpt-5.2"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask with chat_id should succeed");
}

#[tokio::test]
async fn ask_with_different_models() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-deep",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-deep/interactions/"))
        .and(header("interaction-source", "cli"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-deep",
            "chat_id": "chat-deep",
            "status": "COMPLETED",
            "interaction_mode": "SKILL",
            "model_choice": "ADVANCED",
            "responses": [
                {
                    "id": "msg-deep",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Deep research results..."}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "Analyze this complex issue",
        &[],
        None,
        Some("advanced"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask with advanced model should succeed");
}

#[tokio::test]
async fn ask_handles_cancelled_response() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-cancel",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-cancel/interactions/"))
        .and(header("interaction-source", "cli"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-cancel",
            "chat_id": "chat-cancel",
            "status": "CANCELLED",
            "responses": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "Query that gets cancelled",
        &[],
        None,
        Some("gpt-5.2"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask should handle cancelled status");
}

#[tokio::test]
async fn ask_rejects_multi_profile() {
    let target1 = common::test_target("profile1", "http://localhost:1");
    let target2 = common::test_target("profile2", "http://localhost:2");
    let targets = vec![target1, target2];

    let result = run_ask(
        &targets,
        "Hello",
        &[],
        None,
        Some("gpt-5.2"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await;

    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(err.contains("does not support multi-profile"));
}

#[tokio::test]
async fn ask_sends_skill_interaction_mode() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-skill",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-skill/interactions/"))
        .and(header("interaction-source", "cli"))
        .and(body_partial_json(json!({"interaction_mode": "skill"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-skill",
            "chat_id": "chat-skill",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-skill",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Response in skill mode"}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "Test message",
        &[],
        None,
        Some("gpt-5.2"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask should send skill interaction_mode");
}

#[tokio::test]
async fn ask_sends_agent_to_agent_mode_when_enabled() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-a2a",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-a2a/interactions/"))
        .and(header("interaction-source", "cli"))
        .and(body_partial_json(json!({"agent_to_agent_mode": true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-a2a",
            "chat_id": "chat-a2a",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-a2a",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Concise sub-agent response"}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "Test message",
        &[],
        None,
        Some("gpt-5.2"),
        None,
        Some(900),
        true,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask should send agent_to_agent_mode: true");
}

#[tokio::test]
async fn ask_can_disable_agent_to_agent_mode() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-human",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-human/interactions/"))
        .and(header("interaction-source", "cli"))
        .and(body_partial_json(json!({"agent_to_agent_mode": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-human",
            "chat_id": "chat-human",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-human",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Full human-facing response"}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_ask(
        &targets,
        "Test message",
        &[],
        None,
        Some("gpt-5.2"),
        None,
        Some(900),
        false,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_ask should send agent_to_agent_mode: false");
}

const ARTIFACT_ID: &str = "33333333-3333-4333-8333-333333333333";

/// The `GET /artifacts/{id}` response as the server sends it (`ArtifactRead`),
/// without `download_url`.
fn artifact_read() -> serde_json::Value {
    json!({
        "id": ARTIFACT_ID,
        "created_at": "2026-01-02T03:04:05.000000Z",
        "is_user_managed": false,
        "chat_id": "11111111-1111-4111-8111-111111111111",
        "type": "coralogix_metrics",
        "interaction_id": "22222222-2222-4222-8222-222222222222",
        "data_source_id": null,
        "params": {"query": "up", "query_type": "range"},
        "is_owner": true,
        "shared_options": null
    })
}

/// A file the agent wrote, the only type that has `shared_options`.
fn generated_file_read() -> serde_json::Value {
    let mut artifact = artifact_read();
    artifact["type"] = json!("sandbox_generated_file");
    artifact["params"] =
        json!({"file_name": "report.html", "size_bytes": 11, "content_type": "text/html"});
    artifact["is_owner"] = json!(false);
    artifact["shared_options"] =
        json!({"shared_type": "specific_entities", "shared_entity_ids": ["user-1", "user-2"]});
    artifact
}

/// What `-o json` and `-o toon` print for `artifact_read`, before the content.
fn artifact_row() -> serde_json::Value {
    json!({
        "id": ARTIFACT_ID,
        "type": "coralogix_metrics",
        "chat_id": "11111111-1111-4111-8111-111111111111",
        "interaction_id": "22222222-2222-4222-8222-222222222222",
        "created_at": "2026-01-02T03:04:05.000000Z",
        "is_owner": true,
        "params": {"query": "up", "query_type": "range"}
    })
}

/// Runs `cx olly artifacts get` against a mock that serves `artifact` and,
/// from its download URL, `content`. Returns stdout.
async fn run_artifacts_get_cli(
    mut artifact: serde_json::Value,
    content: &[u8],
    args: &[&str],
) -> String {
    let server = MockServer::start().await;
    artifact["download_url"] = json!(format!("{}/mock-storage/artifact", server.uri()));
    Mock::given(method("GET"))
        .and(path(format!("/api/v2/olly/artifacts/{ARTIFACT_ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(artifact))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mock-storage/artifact"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(content))
        .expect(1)
        .mount(&server)
        .await;
    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .args(["olly", "artifacts", "get", ARTIFACT_ID])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[tokio::test]
async fn artifacts_get_json_shows_the_server_fields() {
    let stdout =
        run_artifacts_get_cli(artifact_read(), br#"{"rows": [1, 2]}"#, &["-o", "json"]).await;

    let mut expected = artifact_row();
    expected["content"] = json!([{"rows": [1, 2]}]);
    let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(rows, json!([expected]));
}

#[tokio::test]
async fn artifacts_get_json_generated_file_shows_sharing_and_file() {
    let stdout =
        run_artifacts_get_cli(generated_file_read(), b"<h1>Hi</h1>", &["-o", "json"]).await;

    let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let row = &rows[0];
    assert_eq!(row["params"]["file_name"], "report.html");
    assert_eq!(row["shared_options"]["shared_type"], "specific_entities");
    assert!(row.get("content").is_none(), "{row}");
    let file = row["file"].as_str().expect("file");
    assert!(file.ends_with(".html"), "{file}");
    assert_eq!(take_file(file), b"<h1>Hi</h1>");
}

/// Reads the saved file and removes it.
fn take_file(path: &str) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let _ = std::fs::remove_file(path);
    bytes
}

/// Only generated files are kept as they are, but no other type may lose
/// content that is not JSON.
#[tokio::test]
async fn artifacts_get_saves_unexpected_binary_content() {
    let stdout = run_artifacts_get_cli(artifact_read(), &[0xff, 0xfe], &["-o", "json"]).await;

    let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let file = rows[0]["file"].as_str().expect("file");
    assert!(file.ends_with(".bin"), "{file}");
    assert_eq!(take_file(file), [0xff, 0xfe]);
}

#[tokio::test]
async fn artifacts_get_generated_file_is_saved_in_every_format() {
    let pdf = b"%PDF-1.4\n\xff\xfe\x00";
    let mut artifact = generated_file_read();
    artifact["params"]["file_name"] = json!("report.pdf");

    let stdout = run_artifacts_get_cli(artifact.clone(), pdf, &["-o", "json"]).await;
    let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert!(rows[0].get("content").is_none(), "{rows}");
    let file = rows[0]["file"].as_str().expect("file");
    assert!(file.ends_with(".pdf"), "{file}");
    assert_eq!(take_file(file), pdf);

    let stdout = run_artifacts_get_cli(artifact.clone(), pdf, &["-o", "toon"]).await;
    let rows: serde_json::Value = toon_format::decode_default(stdout.trim_end()).unwrap();
    assert_eq!(take_file(rows[0]["file"].as_str().expect("file")), pdf);

    let stdout = run_artifacts_get_cli(artifact, pdf, &["-o", "text"]).await;
    let (_, file) = stdout.split_once("File saved to: ").expect(&stdout);
    assert_eq!(take_file(file.trim_end()), pdf);
}

/// A generated file is never parsed or unpacked, whatever it holds.
#[tokio::test]
async fn artifacts_get_generated_json_and_gzip_files_are_saved_unchanged() {
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gzip, b"hello").unwrap();
    let gzip = gzip.finish().unwrap();

    let cases: [(&str, &str, &[u8]); 2] = [
        ("data.json", ".json", br#"{ "a":  1 }"#),
        ("logs.tar.gz", ".gz", &gzip),
    ];
    for (file_name, extension, bytes) in cases {
        let mut artifact = generated_file_read();
        artifact["params"]["file_name"] = json!(file_name);
        let stdout = run_artifacts_get_cli(artifact, bytes, &["-o", "json"]).await;
        let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let file = rows[0]["file"].as_str().expect("file");
        assert!(file.ends_with(extension), "{file}");
        assert_eq!(take_file(file), bytes);
    }
}

/// The server's file name must not choose where the file is written.
#[tokio::test]
async fn artifacts_get_generated_file_name_is_not_used_as_a_path() {
    for file_name in ["../../evil.html", "/etc/evil.html", "x.html/../../evil"] {
        let mut artifact = generated_file_read();
        artifact["params"]["file_name"] = json!(file_name);
        let stdout = run_artifacts_get_cli(artifact, b"<h1>Hi</h1>", &["-o", "json"]).await;
        let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let file = rows[0]["file"].as_str().expect("file");
        let saved = std::path::Path::new(file);
        let name = saved.file_name().unwrap().to_str().unwrap();
        assert!(
            name.starts_with(&format!("cx_results_artifact_{ARTIFACT_ID}_")),
            "{file}"
        );
        assert!(!file.contains(".."), "{file}");
        assert!(!file.contains("evil"), "{file}");
        assert_eq!(take_file(file), b"<h1>Hi</h1>");
    }
}

#[tokio::test]
async fn artifacts_get_toon_shows_the_server_fields_and_content() {
    let stdout = run_artifacts_get_cli(artifact_read(), br#"{"rows": 7}"#, &["-o", "toon"]).await;

    let mut expected = artifact_row();
    expected["content"] = json!([{"rows": 7}]);
    let rows: serde_json::Value = toon_format::decode_default(stdout.trim_end()).unwrap();
    assert_eq!(rows, json!([expected]));
}

#[tokio::test]
async fn artifacts_get_toon_spills_large_content_to_a_file() {
    let content = json!([{"text": "x".repeat(200_000)}, {"text": "y"}]);
    let stdout = run_artifacts_get_cli(
        artifact_read(),
        content.to_string().as_bytes(),
        &["-o", "toon"],
    )
    .await;

    let rows: serde_json::Value = toon_format::decode_default(stdout.trim_end()).unwrap();
    let file = rows[0]["file"].as_str().expect("file").to_string();
    let mut expected = artifact_row();
    expected["file"] = json!(file);
    expected["count"] = json!(2);
    assert_eq!(rows, json!([expected]));
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written, content);
    let _ = std::fs::remove_file(file);
}

#[tokio::test]
async fn artifacts_get_text_shows_the_server_fields() {
    let stdout = run_artifacts_get_cli(artifact_read(), b"[1]", &["-o", "text"]).await;
    let header = stdout.split("\n\n").next().unwrap();
    assert_eq!(
        header,
        format!(
            "Artifact ID: {ARTIFACT_ID}\n\
             Type: coralogix_metrics\n\
             Chat ID: 11111111-1111-4111-8111-111111111111\n\
             Interaction ID: 22222222-2222-4222-8222-222222222222\n\
             Created: 2026-01-02T03:04:05.000000Z\n\
             Owner: yes\n\
             Params: {{\"query\":\"up\",\"query_type\":\"range\"}}"
        )
    );

    let stdout = run_artifacts_get_cli(generated_file_read(), b"[1]", &["-o", "text"]).await;
    assert!(stdout.contains("Owner: no\n"), "{stdout}");
    assert!(
        stdout.contains("Shared with: specific_entities (user-1, user-2)\n"),
        "{stdout}"
    );
    let (_, file) = stdout.split_once("File saved to: ").expect(&stdout);
    assert_eq!(take_file(file.trim_end()), b"[1]");
}

#[tokio::test]
async fn artifacts_get_handles_no_download_url() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/v2/olly/artifacts/artifact-no-url"))
        .respond_with(ResponseTemplate::new(200).set_body_json(artifact_read()))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    let tmp_dir = std::env::temp_dir();
    let tmp_str = tmp_dir.to_str().unwrap();

    run_artifacts_get(
        &targets,
        "artifact-no-url",
        OutputFormat::Json,
        None,
        tmp_str,
    )
    .await
    .expect("run_artifacts_get should handle missing download_url");
}

#[tokio::test]
async fn artifacts_get_rejects_multi_profile() {
    let target1 = common::test_target("profile1", "http://localhost:1");
    let target2 = common::test_target("profile2", "http://localhost:2");
    let targets = vec![target1, target2];

    let tmp_dir = std::env::temp_dir();
    let tmp_str = tmp_dir.to_str().unwrap();

    let result =
        run_artifacts_get(&targets, "artifact-123", OutputFormat::Json, None, tmp_str).await;

    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(err.contains("does not support multi-profile"));
}

#[tokio::test]
async fn agent_to_agent_mode_defaults_to_false_in_cli() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-cli-default",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-cli-default/interactions/"))
        .and(body_partial_json(json!({"agent_to_agent_mode": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-cli-default",
            "chat_id": "chat-cli-default",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-cli-default",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Human-facing response"}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    cx_olly(&home)
        .args(["olly", "ask", "Hello there"])
        .assert()
        .success();
}

#[tokio::test]
async fn agent_to_agent_mode_rejects_explicit_value() {
    let home = cli_temp_home();
    cli_write_profile(&home, "http://localhost:1");

    // Bare boolean flag - clap must reject any explicit value before any
    // network call is attempted (asserted by not mounting a mock server).
    let output = cx_olly(&home)
        .args(["olly", "ask", "Hello there", "--agent-to-agent-mode=true"])
        .output()
        .expect("failed to run cx");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unexpected value"), "stderr: {stderr}");
}

#[tokio::test]
async fn agent_to_agent_mode_does_not_swallow_positional_message() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chat-cli-order",
            "title": ""
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/chat-cli-order/interactions/"))
        .and(body_partial_json(json!({
            "agent_to_agent_mode": true,
            "content": [{"type": "input_text", "text": "hello world"}]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "interaction-cli-order",
            "chat_id": "chat-cli-order",
            "status": "COMPLETED",
            "responses": [
                {
                    "id": "msg-cli-order",
                    "role": "assistant",
                    "content": [{"type": "text", "text": "Concise response"}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    // The flag comes *before* the positional message on the command line -
    // since it's a no-value boolean flag, it must not consume "hello world".
    cx_olly(&home)
        .args(["olly", "ask", "--agent-to-agent-mode", "hello world"])
        .assert()
        .success();
}

// ── `ask --model` and `--reasoning-effort` ───────────────────────────────────

const ASK_CHAT_ID: &str = "11111111-1111-4111-8111-111111111111";

/// Run `ask` with `extra` flags and return the body it sent.
async fn ask_body(extra: &[&str]) -> Value {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/v2/olly/v2/chats/{ASK_CHAT_ID}/interactions/"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "i1", "chat_id": ASK_CHAT_ID, "status": "COMPLETED", "responses": []
        })))
        .expect(1)
        .mount(&server)
        .await;
    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    cx_olly(&home)
        .args(["olly", "ask", "Hi", "--chat-id", ASK_CHAT_ID])
        .args(extra)
        .assert()
        .success();
    let requests = server.received_requests().await.unwrap();
    serde_json::from_slice(&requests[0].body).unwrap()
}

#[tokio::test]
async fn ask_leaves_the_model_and_effort_to_the_api_by_default() {
    let body = ask_body(&[]).await;
    assert!(body.get("model_choice").is_none(), "{body}");
    assert!(body.get("reasoning_effort").is_none(), "{body}");
}

#[tokio::test]
async fn ask_sends_the_model_alias_and_effort() {
    let body = ask_body(&["--model", "gpt-balanced", "--reasoning-effort", "high"]).await;
    assert_eq!(body["model_choice"], "gpt-balanced");
    assert_eq!(body["reasoning_effort"], "high");
}

/// Run a failing `ask`, answered with `response`, and return its stderr.
async fn failed_ask_stderr(response: ResponseTemplate, args: &[&str]) -> String {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v2/olly/v2/chats/"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"id": ASK_CHAT_ID, "title": ""})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/v2/olly/v2/chats/{ASK_CHAT_ID}/interactions/"
        )))
        .respond_with(response)
        .expect(1)
        .mount(&server)
        .await;
    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .args(["olly", "ask", "Hi"])
        .args(args)
        .output()
        .expect("cx must run");
    assert!(!output.status.success());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Run `ask` with an unserved model and return its stderr.
async fn unserved_model_stderr(extra: &[&str]) -> String {
    let response = ResponseTemplate::new(400).set_body_json(json!({
        "detail": "Model 'gpt-5.5' is not available in this environment. Use 'gpt-balanced' instead.",
        "code": "model_not_available",
        "model": "gpt-5.5",
        "suggested_model": "gpt-balanced"
    }));
    failed_ask_stderr(response, &[&["--model", "gpt-5.5"], extra].concat()).await
}

#[tokio::test]
async fn ask_failing_on_a_new_chat_shows_the_suggested_alias_and_the_chat_to_reuse() {
    let stderr = unserved_model_stderr(&[]).await;
    assert!(stderr.contains("Use 'gpt-balanced' instead."), "{stderr}");
    assert!(
        stderr.contains(&format!("--chat-id {ASK_CHAT_ID}")),
        "{stderr}"
    );
}

#[tokio::test]
async fn ask_failing_on_an_existing_chat_shows_only_the_api_error() {
    let stderr = unserved_model_stderr(&["--chat-id", ASK_CHAT_ID]).await;
    assert!(stderr.contains("Use 'gpt-balanced' instead."), "{stderr}");
    assert!(!stderr.contains("If you retry"), "{stderr}");
}

fn assert_check_hint(stderr: &str, suffix: &str) {
    let hint = format!("Check before you retry: cx olly chats get {ASK_CHAT_ID}{suffix}");
    assert!(stderr.lines().any(|l| l.ends_with(&hint)), "{stderr}");
    assert!(!stderr.contains("If you retry"), "{stderr}");
}

#[tokio::test]
async fn ask_timing_out_on_a_new_chat_says_to_check_before_retrying() {
    let response = ResponseTemplate::new(200)
        .set_delay(Duration::from_secs(4))
        .set_body_json(json!({}));
    let stderr = failed_ask_stderr(response, &["--http-timeout", "2"]).await;
    assert!(stderr.contains("HTTP request timed out"), "{stderr}");
    assert_check_hint(&stderr, "");
}

#[tokio::test]
async fn ask_with_an_unclear_failure_on_a_new_chat_says_to_check_before_retrying() {
    for status in [408, 500, 504] {
        let stderr = failed_ask_stderr(ResponseTemplate::new(status), &["-p", "default"]).await;
        assert!(stderr.contains(&status.to_string()), "{stderr}");
        assert_check_hint(&stderr, " -p default");
    }
}

#[tokio::test]
async fn ask_forbidden_on_a_new_chat_shows_the_chat_to_reuse() {
    let stderr = failed_ask_stderr(ResponseTemplate::new(403), &[]).await;
    assert!(
        stderr.contains(&format!(
            "If you retry, reuse the new chat: --chat-id {ASK_CHAT_ID}"
        )),
        "{stderr}"
    );
    assert!(!stderr.contains("may still be working"), "{stderr}");
}

// ── `ask --no-wait` and `interactions get` ───────────────────────────────────

#[tokio::test]
async fn ask_no_wait_does_not_block_and_prints_the_next_command() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/",
        ))
        .and(body_partial_json(json!({"should_block": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "in_progress",
            "responses": null
        })))
        .expect(2)
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .env("NO_COLOR", "1")
        .args([
            "olly",
            "ask",
            "Investigate the checkout latency",
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
            "--no-wait",
            "-o",
            "text",
        ])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success(), "{output:?}");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Status: in_progress"), "stdout: {stdout}");
    assert!(
        stdout
            .trim_end()
            .ends_with("cx olly interactions get 11111111-1111-4111-8111-111111111111 22222222-2222-4222-8222-222222222222"),
        "stdout: {stdout}"
    );

    // A selected profile is repeated, so the copied command reaches the same team.
    let output = cx_olly(&home)
        .env("NO_COLOR", "1")
        .args(["-p", "default", "olly", "ask", "Again", "--no-wait"])
        .args([
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
            "-o",
            "text",
        ])
        .output()
        .expect("failed to run cx");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .trim_end()
            .ends_with("cx olly interactions get 11111111-1111-4111-8111-111111111111 22222222-2222-4222-8222-222222222222 -p default"),
        "stdout: {stdout}"
    );

    // The timeout only applies to blocking requests, so it is not sent.
    let requests = server.received_requests().await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert!(body.get("timeout_seconds").is_none(), "body: {body}");
}

#[tokio::test]
async fn ask_no_wait_hint_names_the_writable_profile_that_ran_it() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "in_progress",
            "responses": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());
    std::fs::write(
        home.join(".cx").join("profiles").join("ro.toml"),
        "region = \"us1\"\nread_only = true\n",
    )
    .unwrap();

    let output = cx_olly(&home)
        .env("NO_COLOR", "1")
        .args(["-p", "ro", "-p", "default", "olly", "ask", "Investigate"])
        .args([
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
            "--no-wait",
            "-o",
            "text",
        ])
        .output()
        .expect("failed to run cx");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.trim_end().ends_with(" -p default"),
        "output: {output:?}"
    );
}

#[tokio::test]
async fn blocking_ask_that_is_still_in_progress_points_at_interactions_get() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/",
        ))
        .and(body_partial_json(json!({"should_block": true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "in_progress",
            "responses": null
        })))
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .env("NO_COLOR", "1")
        .args([
            "olly",
            "ask",
            "Investigate",
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
        ])
        .args(["-o", "text"])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success(), "{output:?}");

    // Running `ask` again would send the question again.
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .trim_end()
            .ends_with("cx olly interactions get 11111111-1111-4111-8111-111111111111 22222222-2222-4222-8222-222222222222"),
        "stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Run this command again"),
        "stdout: {stdout}"
    );
}

#[tokio::test]
async fn ask_no_wait_json_has_the_ask_shape() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "in_progress",
            "responses": null
        })))
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .args([
            "olly",
            "ask",
            "Investigate",
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
            "--no-wait",
            "-o",
            "json",
        ])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success(), "{output:?}");
    let v: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        v,
        json!([{
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "interaction_id": "22222222-2222-4222-8222-222222222222",
            "status": "in_progress"
        }])
    );
}

#[tokio::test]
async fn ask_without_no_wait_still_blocks() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/",
        ))
        .and(body_partial_json(
            json!({"should_block": true, "timeout_seconds": 900}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "status": "completed",
            "responses": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    cx_olly(&home)
        .args([
            "olly",
            "ask",
            "Quick one",
            "--chat-id",
            "11111111-1111-4111-8111-111111111111",
        ])
        .assert()
        .success();
}

#[test]
fn ask_no_wait_rejects_timeout() {
    let home = cli_temp_home();
    cli_write_profile(&home, "http://127.0.0.1:1");

    let output = cx_olly(&home)
        .args(["olly", "ask", "Investigate", "--no-wait", "--timeout", "60"])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot be used with"), "stderr: {stderr}");
}

/// Runs `cx olly interactions get` against a mock that answers with `status`
/// and `responses`, and returns stdout.
async fn interactions_get_stdout(
    status: &str,
    responses: serde_json::Value,
    format: &str,
) -> String {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/api/v2/olly/v2/chats/11111111-1111-4111-8111-111111111111/interactions/22222222-2222-4222-8222-222222222222",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "created_at": "2026-11-23T10:00:00Z",
            "status": status,
            "model_choice": "gpt-5.2",
            "reasoning_effort": null,
            "responses": responses
        })))
        .expect(1)
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .env("NO_COLOR", "1")
        .args([
            "olly",
            "interactions",
            "get",
            "11111111-1111-4111-8111-111111111111",
            "22222222-2222-4222-8222-222222222222",
            "-o",
            format,
        ])
        .output()
        .expect("failed to run cx");
    assert!(output.status.success(), "{status}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn answer(text: &str) -> serde_json::Value {
    json!([{
        "id": "msg-1",
        "role": "assistant",
        "content": [{"type": "text", "text": text}]
    }])
}

#[tokio::test]
async fn interactions_get_prints_the_answer_for_statuses_that_have_one() {
    for status in ["completed", "stopped", "timed_out"] {
        let stdout =
            interactions_get_stdout(status, answer("Latency rose at 14:02."), "text").await;
        assert!(
            stdout.contains(&format!("Status: {status}")),
            "stdout: {stdout}"
        );
        assert!(
            stdout.contains("Latency rose at 14:02."),
            "stdout: {stdout}"
        );
    }
}

#[tokio::test]
async fn interactions_get_says_plainly_when_there_is_no_answer() {
    let stdout = interactions_get_stdout("in_progress", json!(null), "text").await;
    assert!(stdout.contains("Status: in_progress"), "stdout: {stdout}");
    assert!(stdout.contains("No answer yet"), "stdout: {stdout}");

    let stdout = interactions_get_stdout("error", json!(null), "text").await;
    assert!(stdout.contains("Status: error"), "stdout: {stdout}");
    assert!(stdout.contains("There is no answer"), "stdout: {stdout}");
}

#[tokio::test]
async fn interactions_get_json_has_the_ask_shape() {
    let stdout = interactions_get_stdout("completed", answer("Done."), "json").await;
    let v: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        v,
        json!([{
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "interaction_id": "22222222-2222-4222-8222-222222222222",
            "status": "completed",
            "response": "Done.",
            "model_choice": "gpt-5.2"
        }])
    );
}

#[tokio::test]
async fn interactions_get_rejects_multi_profile() {
    let targets = vec![
        common::test_target("a", "http://127.0.0.1:1"),
        common::test_target("b", "http://127.0.0.1:1"),
    ];
    let err = run_interactions_get(
        &targets,
        "11111111-1111-4111-8111-111111111111",
        "22222222-2222-4222-8222-222222222222",
        OutputFormat::Json,
    )
    .await
    .expect_err("multi-profile must be rejected");
    assert!(err.to_string().contains("multi-profile"), "{err}");
}

// ── `artifacts list` filters and pagination ──────────────────────────────────

fn artifact_list_item() -> serde_json::Value {
    json!({
        "id": "artifact-1",
        "created_at": "2026-01-02T03:04:05.000000Z",
        "is_user_managed": false,
        "chat_id": "11111111-1111-4111-8111-111111111111",
        "type": "coralogix_metrics",
        "interaction_id": "22222222-2222-4222-8222-222222222222",
        "data_source_id": null,
        "chat_title": "Checkout latency",
        "chat_type": "api"
    })
}

/// Runs `cx olly artifacts list <args>` against a mock that answers every
/// list request, and returns the output plus the query pairs of each request
/// the CLI sent.
async fn run_artifacts_list_cli(
    args: &[&str],
) -> (std::process::Output, Vec<Vec<(String, String)>>) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v2/olly/artifacts/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([artifact_list_item()])))
        .mount(&server)
        .await;

    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());

    let output = cx_olly(&home)
        .args(["olly", "artifacts", "list"])
        .args(args)
        .output()
        .expect("failed to run cx");

    let queries = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| {
            request
                .url
                .query_pairs()
                .map(|(name, value)| (name.into_owned(), value.into_owned()))
                .collect()
        })
        .collect();
    (output, queries)
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

#[tokio::test]
async fn artifacts_list_without_flags_sends_no_query() {
    let (output, queries) = run_artifacts_list_cli(&[]).await;

    assert!(output.status.success(), "{output:?}");
    assert_eq!(queries, vec![pairs(&[])]);
}

#[tokio::test]
async fn artifacts_list_sends_each_filter_as_its_query_param() {
    let cases: [(&[&str], (&str, &str)); 6] = [
        (
            &["--chat-id", "11111111-1111-4111-8111-111111111111"],
            ("chat_id", "11111111-1111-4111-8111-111111111111"),
        ),
        (
            &["--type", "sandbox_generated_file"],
            ("artifact_type", "sandbox_generated_file"),
        ),
        (
            &["--start", "2026-01-01T00:00:00Z"],
            ("start_time", "2026-01-01T00:00:00.000000Z"),
        ),
        (
            &["--end", "2026-01-02T03:04:05.123456Z"],
            ("end_time", "2026-01-02T03:04:05.123456Z"),
        ),
        (&["--limit", "5"], ("limit", "5")),
        (&["--offset", "0"], ("offset", "0")),
    ];

    for (args, expected) in cases {
        let (output, queries) = run_artifacts_list_cli(args).await;

        assert!(output.status.success(), "{args:?}: {output:?}");
        assert_eq!(queries, vec![pairs(&[expected])], "{args:?}");
    }
}

#[tokio::test]
async fn artifacts_list_combines_filters() {
    let (output, queries) = run_artifacts_list_cli(&[
        "--chat-id",
        "11111111-1111-4111-8111-111111111111",
        "--type",
        "coralogix_dataprime",
        "--start",
        "2026-01-01T00:00:00Z",
        "--end",
        "2026-01-02T00:00:00+02:00",
        "--limit",
        "5",
        "--offset",
        "5",
    ])
    .await;

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        queries,
        vec![pairs(&[
            ("chat_id", "11111111-1111-4111-8111-111111111111"),
            ("artifact_type", "coralogix_dataprime"),
            ("start_time", "2026-01-01T00:00:00.000000Z"),
            ("end_time", "2026-01-01T22:00:00.000000Z"),
            ("limit", "5"),
            ("offset", "5"),
        ])]
    );
}

#[tokio::test]
async fn artifacts_list_sends_relative_time_as_iso8601() {
    let before = chrono::Utc::now() - chrono::Duration::hours(1);
    let (output, queries) = run_artifacts_list_cli(&["--start", "now-1h"]).await;
    let after = chrono::Utc::now() - chrono::Duration::hours(1);

    assert!(output.status.success(), "{output:?}");
    let (name, value) = &queries[0][0];
    assert_eq!(name, "start_time");
    let sent = chrono::DateTime::parse_from_rfc3339(value).expect("ISO 8601 start_time");
    // The CLI sends microsecond precision, so allow for the truncation.
    assert!(
        sent >= before - chrono::Duration::microseconds(1) && sent <= after,
        "start_time {value} is not one hour ago"
    );
}

#[tokio::test]
async fn artifacts_list_rejects_bad_flags_before_any_request() {
    let cases: [(&[&str], &str); 4] = [
        (&["--type", "coralogix_logs"], "schema_health_suggestions"),
        (&["--offset", "-1"], "unexpected argument '-1'"),
        (&["--limit", "0"], "0 is not in"),
        (&["--start", "not-a-time"], "Could not parse time"),
    ];

    for (args, expected_stderr) in cases {
        let (output, queries) = run_artifacts_list_cli(args).await;

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        assert!(stderr.contains(expected_stderr), "{args:?}: {stderr}");
        assert!(queries.is_empty(), "{args:?} sent a request: {queries:?}");
    }
}

#[tokio::test]
async fn artifacts_list_shows_type_and_chat() {
    let (output, _) = run_artifacts_list_cli(&[]).await;
    let text = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "ID",
        "TYPE",
        "CHAT",
        "CREATED",
        "artifact-1",
        "coralogix_metrics",
        "Checkout latency",
        "2026-01-02T03:04:05.000000Z",
    ] {
        assert!(text.contains(expected), "missing {expected}: {text}");
    }

    let (output, _) = run_artifacts_list_cli(&["-o", "json"]).await;
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        rows,
        json!([{
            "id": "artifact-1",
            "type": "coralogix_metrics",
            "chat_id": "11111111-1111-4111-8111-111111111111",
            "chat_title": "Checkout latency",
            "chat_type": "api",
            "interaction_id": "22222222-2222-4222-8222-222222222222",
            "created_at": "2026-01-02T03:04:05.000000Z"
        }])
    );

    let (output, _) = run_artifacts_list_cli(&["-o", "toon"]).await;
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("coralogix_metrics"));
}

/// IDs are part of the URL path, so anything that is not a UUID must be
/// rejected before a request is sent: `..` would reach another endpoint.
#[tokio::test]
async fn path_ids_that_are_not_uuids_send_no_request() {
    let server = MockServer::start().await;
    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());
    let well_formed = "11111111-1111-4111-8111-111111111111";

    let cases: [&[&str]; 5] = [
        &["interactions", "get", "..", ".."],
        &["interactions", "get", well_formed, ".."],
        &[
            "interactions",
            "get",
            "11111111-1111-4111-8111-111111111111/../../admin",
            well_formed,
        ],
        &["ask", "hi", "--no-wait", "--chat-id", "../admin"],
        &["artifacts", "get", ".."],
    ];
    for args in cases {
        let output = cx_olly(&home)
            .arg("olly")
            .args(args)
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{args:?}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("UUID"), "{args:?}: {stderr}");
    }
    let requests = server.received_requests().await.unwrap();
    assert!(requests.is_empty(), "requests were sent: {requests:?}");
}
