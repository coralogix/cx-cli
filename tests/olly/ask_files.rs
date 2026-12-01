//! `cx olly ask --file`, driven through the real binary. The mock server
//! stands in for the Olly API and for the storage the files are uploaded to.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{cli_temp_home, cli_write_profile, cx_olly};

const OPTIONS: &str = "/api/v2/olly/user-files/upload-options";
const UPLOAD_URL: &str = "/api/v2/olly/user-files/upload-url";
const CHATS: &str = "/api/v2/olly/v2/chats/";
const CHAT_ID: &str = "11111111-1111-4111-8111-111111111111";
const PNG_ID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const CSV_ID: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";

fn interactions_path() -> String {
    format!("{CHATS}{CHAT_ID}/interactions/")
}

fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let file = dir.join(name);
    fs::write(&file, bytes).unwrap();
    file
}

async fn mount_options(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(OPTIONS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "allowed_content_types": [
                "image/jpeg", "image/png", "image/webp", "application/pdf",
                "application/json", "text/csv", "text/plain", "text/markdown"
            ],
            "max_file_size_bytes": 2000,
            "max_plaintext_total_size_bytes": 200,
            "max_files_per_message": 5,
            "plaintext_content_types": [
                "application/json", "text/csv", "text/plain", "text/markdown"
            ]
        })))
        .mount(server)
        .await;
}

/// Olly registers `file_name` as `user_file_id` and points at `/storage/<id>`.
async fn mount_upload_url(server: &MockServer, file_name: &str, content_type: &str, id: &str) {
    Mock::given(method("POST"))
        .and(path(UPLOAD_URL))
        .and(body_partial_json(
            json!({"file_name": file_name, "content_type": content_type}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "user_file_id": id,
            "presigned_post": {
                "url": format!("{}/storage/{id}", server.uri()),
                "fields": {"key": format!("team/{id}"), "policy": "signed-policy"}
            }
        })))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_storage(server: &MockServer, id: &str, status: u16) {
    Mock::given(method("POST"))
        .and(path(format!("/storage/{id}")))
        .respond_with(ResponseTemplate::new(status).set_body_string("EntityTooLarge"))
        .expect(1)
        .mount(server)
        .await;
}

async fn mount_create_chat(server: &MockServer, times: u64) {
    Mock::given(method("POST"))
        .and(path(CHATS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": CHAT_ID})))
        .expect(times)
        .mount(server)
        .await;
}

async fn mount_send(server: &MockServer, body: Value, times: u64) {
    Mock::given(method("POST"))
        .and(path(interactions_path()))
        .and(body_partial_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": CHAT_ID,
            "status": "COMPLETED",
            "responses": []
        })))
        .expect(times)
        .mount(server)
        .await;
}

/// A server where no chat may be created and no message sent.
async fn server_that_expects_no_message() -> MockServer {
    let server = MockServer::start().await;
    mount_options(&server).await;
    mount_create_chat(&server, 0).await;
    mount_send(&server, json!({}), 0).await;
    server
}

fn run(server: &MockServer, args: &[&str]) -> std::process::Output {
    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());
    cx_olly(&home)
        .args(["olly", "ask", "What is wrong here?"])
        .args(args)
        .output()
        .expect("failed to run cx")
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[tokio::test]
async fn ask_uploads_files_then_attaches_them() {
    let server = MockServer::start().await;
    mount_options(&server).await;
    mount_upload_url(&server, "error.png", "image/png", PNG_ID).await;
    mount_upload_url(&server, "requests.csv", "text/csv", CSV_ID).await;
    mount_storage(&server, PNG_ID, 204).await;
    mount_storage(&server, CSV_ID, 204).await;
    mount_create_chat(&server, 1).await;
    mount_send(&server, json!({"user_file_ids": [PNG_ID, CSV_ID]}), 1).await;

    let dir = cli_temp_home();
    let png = write_file(&dir, "error.png", b"png-bytes");
    let csv = write_file(&dir, "requests.csv", b"a,b\n1,2\n");

    let output = run(
        &server,
        &[
            "--file",
            png.to_str().unwrap(),
            "--file",
            csv.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let requests = server.received_requests().await.unwrap();
    let order: Vec<&str> = requests.iter().map(|r| r.url.path()).collect();
    let create_chat = order.iter().position(|p| *p == CHATS).unwrap();
    let last_upload = order
        .iter()
        .rposition(|p| p.starts_with("/storage/"))
        .unwrap();
    assert!(
        last_upload < create_chat,
        "chat created before the uploads: {order:?}"
    );

    let upload = requests
        .iter()
        .find(|r| r.url.path() == format!("/storage/{PNG_ID}"))
        .unwrap();
    assert!(
        !upload.headers.contains_key("authorization"),
        "the storage upload must not carry the Coralogix credentials"
    );
    let body = String::from_utf8_lossy(&upload.body);
    let field = body.find("name=\"policy\"").expect("policy field");
    let file = body.find("name=\"file\"").expect("file part");
    assert!(field < file, "the fields must come before the file");
    assert!(
        !body[file + 1..].contains("; name=\""),
        "the file must be the last form part"
    );
    assert!(body.contains("filename=\"error.png\""), "{body}");
    assert!(body.contains("png-bytes"), "{body}");
}

#[tokio::test]
async fn ask_with_file_continues_a_chat_without_waiting() {
    let server = MockServer::start().await;
    mount_options(&server).await;
    mount_upload_url(&server, "notes.md", "text/markdown", CSV_ID).await;
    mount_storage(&server, CSV_ID, 204).await;
    mount_create_chat(&server, 0).await;
    mount_send(
        &server,
        json!({"user_file_ids": [CSV_ID], "should_block": false}),
        1,
    )
    .await;

    let dir = cli_temp_home();
    let notes = write_file(&dir, "notes.md", b"# notes");

    let output = run(
        &server,
        &[
            "--file",
            notes.to_str().unwrap(),
            "--chat-id",
            CHAT_ID,
            "--no-wait",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
}

#[tokio::test]
async fn ask_without_file_sends_no_user_file_ids() {
    let server = MockServer::start().await;
    mount_create_chat(&server, 1).await;
    mount_send(&server, json!({}), 1).await;

    let output = run(&server, &[]);
    assert!(output.status.success(), "{}", stderr(&output));

    let requests = server.received_requests().await.unwrap();
    let message = requests
        .iter()
        .find(|r| r.url.path() == interactions_path())
        .unwrap();
    let body: Value = serde_json::from_slice(&message.body).unwrap();
    assert!(body.get("user_file_ids").is_none(), "{body}");
    assert!(!requests.iter().any(|r| r.url.path().contains("user-files")));
}

#[tokio::test]
async fn bad_files_fail_before_any_request() {
    let dir = cli_temp_home();
    let zip = write_file(&dir, "logs.zip", b"zip");
    let missing = dir.join("missing.png");

    for (file, expected) in [
        (&zip, "Unsupported file type"),
        (&missing, "Cannot read file"),
    ] {
        let server = server_that_expects_no_message().await;
        let output = run(&server, &["--file", file.to_str().unwrap()]);
        assert!(!output.status.success());
        let stderr = stderr(&output);
        assert!(stderr.contains(expected), "{stderr}");
        assert!(
            stderr.contains(file.file_name().unwrap().to_str().unwrap()),
            "{stderr}"
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn file_over_the_limit_fails_before_the_upload() {
    let server = server_that_expects_no_message().await;
    let dir = cli_temp_home();
    let big = write_file(&dir, "big.csv", &[b'x'; 201]);

    let output = run(&server, &["--file", big.to_str().unwrap()]);
    assert!(!output.status.success());
    let stderr = stderr(&output);
    assert!(
        stderr.contains("big.csv") && stderr.contains("too large"),
        "{stderr}"
    );
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "only upload-options");
}

#[tokio::test]
async fn failed_upload_sends_no_message() {
    let server = server_that_expects_no_message().await;
    mount_upload_url(&server, "error.png", "image/png", PNG_ID).await;
    mount_storage(&server, PNG_ID, 403).await;
    let dir = cli_temp_home();
    let png = write_file(&dir, "error.png", b"png-bytes");

    let output = run(&server, &["--file", png.to_str().unwrap()]);
    assert!(!output.status.success());
    let stderr = stderr(&output);
    assert!(stderr.contains("EntityTooLarge"), "{stderr}");
    assert!(
        stderr.contains("Failed to upload") && stderr.contains("error.png"),
        "{stderr}"
    );
}

#[tokio::test]
async fn api_key_refused_for_attachments_is_explained() {
    for status in [401, 403] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(OPTIONS))
            .respond_with(ResponseTemplate::new(status))
            .mount(&server)
            .await;
        mount_create_chat(&server, 0).await;
        let dir = cli_temp_home();
        let png = write_file(&dir, "error.png", b"png-bytes");

        let output = run(&server, &["--file", png.to_str().unwrap()]);
        assert!(!output.status.success());
        let stderr = stderr(&output);
        assert!(stderr.contains("file attachments"), "{stderr}");
        assert!(stderr.contains("logged-in profile"), "{stderr}");
    }
}
