//! `cx olly ask --repo`, driven through the real binary.

use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{cli_temp_home, cli_write_profile, cx_olly};

const DATA_SOURCES: &str = "/api/v2/olly/data-sources/";
const SOURCE_ID: &str = "33333333-3333-4333-8333-333333333333";
const CHATS: &str = "/api/v2/olly/v2/chats/";
const CHAT_ID: &str = "11111111-1111-4111-8111-111111111111";

fn repositories_path() -> String {
    format!("/api/v2/olly/data-sources/github/{SOURCE_ID}/repositories")
}

fn interactions_path() -> String {
    format!("{CHATS}{CHAT_ID}/interactions/")
}

fn github_source(expired: bool) -> Value {
    json!({
        "id": SOURCE_ID,
        "type": "github",
        "config": {"github_organization_name": "acme", "is_data_source_expired": expired}
    })
}

async fn mount_data_sources(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(DATA_SOURCES))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn mount_repositories(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(repositories_path()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"name": "checkout", "full_name": "acme/checkout"},
            {"name": "Web.App", "full_name": "acme/Web.App"},
            {"name": "other", "full_name": "acme/other"}
        ])))
        .mount(server)
        .await;
}

async fn mount_chat(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path(CHATS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": CHAT_ID})))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(interactions_path()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "22222222-2222-4222-8222-222222222222",
            "chat_id": CHAT_ID,
            "status": "COMPLETED",
            "responses": []
        })))
        .mount(server)
        .await;
}

fn run(server: &MockServer, args: &[&str]) -> std::process::Output {
    let home = cli_temp_home();
    cli_write_profile(&home, &server.uri());
    cx_olly(&home)
        .args(["olly", "ask", "Which code throws this?", "-o", "json"])
        .args(args)
        .output()
        .expect("failed to run cx")
}

fn stderr(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The Olly requests in order, without the `whoami` for the console link.
async fn requested_paths(server: &MockServer) -> Vec<String> {
    let requests = server.received_requests().await.unwrap();
    let paths = requests.iter().map(|r| r.url.path().to_string());
    paths.filter(|p| p.starts_with("/api/v2/olly/")).collect()
}

async fn sent_message(server: &MockServer) -> Value {
    let requests = server.received_requests().await.unwrap();
    let message = requests
        .iter()
        .find(|r| r.url.path() == interactions_path())
        .expect("a message was sent");
    serde_json::from_slice(&message.body).unwrap()
}

/// Run `ask` and expect it to fail with no chat created and no message sent.
async fn assert_fails_before_any_chat(server: &MockServer, args: &[&str], expected: &str) {
    let output = run(server, args);
    assert!(!output.status.success());
    let stderr = stderr(&output);
    assert!(stderr.contains(expected), "{stderr}");
    let paths = requested_paths(server).await;
    assert!(!paths.iter().any(|p| p.starts_with(CHATS)), "{paths:?}");
}

#[tokio::test]
async fn ask_checks_repositories_then_attaches_them() {
    for chat_args in [&[][..], &["--chat-id", CHAT_ID, "--no-wait"][..]] {
        let server = MockServer::start().await;
        let sources = json!([{"id": "x", "type": "gitlab", "config": {}}, github_source(false)]);
        mount_data_sources(&server, ResponseTemplate::new(200).set_body_json(sources)).await;
        mount_repositories(&server).await;
        mount_chat(&server).await;

        let mut args = vec!["--repo", "acme/checkout", "--repo", "acme/Web.App"];
        args.extend(["--repo", "acme/checkout"]);
        args.extend(chat_args);
        let output = run(&server, &args);
        assert!(output.status.success(), "{}", stderr(&output));

        assert_eq!(
            sent_message(&server).await["data_sources"],
            json!([{
                "type": "github",
                "data_source_id": SOURCE_ID,
                "repositories": ["checkout", "Web.App"]
            }])
        );
        let mut expected = vec![DATA_SOURCES.to_string(), repositories_path()];
        if chat_args.is_empty() {
            expected.push(CHATS.to_string());
        }
        expected.push(interactions_path());
        assert_eq!(requested_paths(&server).await, expected);
        let requests = server.received_requests().await.unwrap();
        assert_eq!(
            requests[1].url.query(),
            Some("include=checkout&include=Web.App")
        );

        let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            printed[0]["repositories"],
            json!(["acme/checkout", "acme/Web.App"])
        );
    }
}

#[tokio::test]
async fn ask_without_repo_looks_nothing_up() {
    let server = MockServer::start().await;
    mount_chat(&server).await;

    let output = run(&server, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(sent_message(&server).await.get("data_sources").is_none());
    assert_eq!(
        requested_paths(&server).await,
        [CHATS.to_string(), interactions_path()]
    );
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(printed[0].get("repositories").is_none(), "{printed}");
}

#[tokio::test]
async fn unusable_connection_fails_before_any_chat() {
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    for (response, expected) in [
        (ok(json!([])), "GitHub is not connected"),
        (ok(json!([github_source(true)])), "Reconnect GitHub"),
        (ResponseTemplate::new(403), "A team API key does not work"),
    ] {
        let server = MockServer::start().await;
        mount_data_sources(&server, response).await;
        mount_chat(&server).await;
        assert_fails_before_any_chat(&server, &["--repo", "acme/checkout"], expected).await;
    }
}

#[tokio::test]
async fn unreachable_repositories_are_named_before_any_chat() {
    for (repos, missing) in [
        (&["acme/chekout"][..], "acme/chekout"),
        (&["other/checkout"], "other/checkout"),
        (&["acme/Checkout"], "acme/Checkout"),
        (
            &["acme/chekout", "acme/checkout", "other/api"],
            "acme/chekout, other/api",
        ),
    ] {
        let server = MockServer::start().await;
        let sources = json!([github_source(false)]);
        mount_data_sources(&server, ResponseTemplate::new(200).set_body_json(sources)).await;
        mount_repositories(&server).await;
        mount_chat(&server).await;
        let args: Vec<&str> = repos.iter().flat_map(|r| ["--repo", *r]).collect();
        let expected =
            format!("organization 'acme', or the Olly integration can't access it: {missing}. ");
        assert_fails_before_any_chat(&server, &args, &expected).await;
    }
}

#[tokio::test]
async fn unreadable_file_fails_before_the_repository_lookup() {
    for repo in ["acme/checkout", "acme/chekout"] {
        let server = MockServer::start().await;
        let sources = json!([github_source(false)]);
        mount_data_sources(&server, ResponseTemplate::new(200).set_body_json(sources)).await;
        mount_repositories(&server).await;

        let output = run(&server, &["--file", "/no/such/eror.png", "--repo", repo]);
        assert!(!output.status.success());
        let stderr = stderr(&output);
        assert!(stderr.contains("Cannot read file"), "{stderr}");
        assert!(requested_paths(&server).await.is_empty());
    }
}

#[tokio::test]
async fn invalid_repositories_fail_before_any_request() {
    let six: Vec<String> = (0..6).map(|i| format!("--repo=acme/repo-{i}")).collect();
    let six: Vec<&str> = six.iter().map(String::as_str).collect();
    for (args, expected) in [
        (&["--repo", "checkout"][..], "expected org/repo"),
        (&six, "Too many repositories: 6"),
    ] {
        let server = MockServer::start().await;
        let output = run(&server, args);
        assert!(!output.status.success());
        assert!(stderr(&output).contains(expected), "{}", stderr(&output));
        assert!(requested_paths(&server).await.is_empty());
    }
}
