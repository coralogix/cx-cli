#[path = "../common/mod.rs"]
mod common;

use std::fs;
use std::time::Duration;

use assert_cmd::Command;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::users::run_search;
use coralogix_cli::config::OutputFormat;

const SEARCH_PATH: &str = "/mgmt/openapi/5/aaa/teams/v2/12345/search";

async fn mount_whoami(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/identity/whoami"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "team_id": 12345 })))
        .mount(server)
        .await;
}

/// Runs the real `cx` binary against `server` with a throwaway profile, so a
/// test can read what the command prints.
fn cx(server: &MockServer) -> Command {
    let home = std::env::temp_dir().join(format!(
        "cx_users_test_{}_{}",
        std::process::id(),
        server.address().port()
    ));
    let profiles = home.join(".cx").join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    fs::write(
        profiles.join("default.toml"),
        format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\napi_key = \"test-key\"\nregion = \"{}\"\n",
            server.uri()
        ),
    )
    .unwrap();
    fs::write(
        home.join(".cx").join("config.toml"),
        "default_profile = \"default\"\n",
    )
    .unwrap();

    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", &home)
        .env("CX_NO_CONSOLE_LINK", "1")
        .env_remove("CX_API_KEY")
        .env_remove("CX_REGION")
        .env_remove("CX_PROFILE");
    cmd
}

#[tokio::test]
async fn search_users_from_mock() {
    let server = MockServer::start().await;
    mount_whoami(&server).await;

    let body = json!({
        "users": [
            { "userId": "u-001", "firstName": "Jane", "lastName": "Doe", "email": "jane@example.com", "status": "active" }
        ]
    });

    Mock::given(method("GET"))
        .and(path(SEARCH_PATH))
        .and(query_param("pageSize", "300"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_search(&[target], None, None, None, None, false, OutputFormat::Json)
        .await
        .expect("run_search should succeed");
}

/// `--all` and `--query` both follow nextPageToken until the API omits it,
/// and `--query` keeps only the users whose name or email contains it.
#[tokio::test]
async fn search_users_query_filters_and_all_walks_every_page() {
    let cases: [(&[&str], &[&str]); 2] = [
        (&["--query", "DOE"], &["u-002"]),
        (&["--all"], &["u-001", "u-002"]),
    ];
    for (args, expected_ids) in cases {
        let server = MockServer::start().await;
        mount_whoami(&server).await;
        Mock::given(method("GET"))
            .and(path(SEARCH_PATH))
            .and(query_param_is_missing("pageToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "users": [{ "userId": "u-001", "username": "jane@example.com" }],
                "nextPageToken": 1
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(SEARCH_PATH))
            .and(query_param("pageToken", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "users": [{ "userId": "u-002", "username": "john.doe@example.com" }]
            })))
            .expect(1)
            .mount(&server)
            .await;

        let output = cx(&server)
            .args(["iam", "users", "search", "-o", "json"])
            .args(args)
            .output()
            .expect("failed to run cx");
        assert!(output.status.success(), "{output:?}");
        let users: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
        let ids: Vec<&str> = users
            .as_array()
            .expect("stdout is a JSON array")
            .iter()
            .filter_map(|u| u["user_id"].as_str())
            .collect();
        assert_eq!(ids, expected_ids, "args: {args:?}");
    }
}

/// A server that repeats a page token, right away (`1 → 1`) or later in a
/// cycle (`1 → 2 → 1`), must not make the walk loop forever.
#[tokio::test]
async fn search_all_stops_when_a_page_token_repeats() {
    // Each case maps the request's pageToken (None = first page) to the
    // nextPageToken the server answers with.
    let cases: [&[(Option<&str>, i64)]; 2] = [
        &[(None, 1), (Some("1"), 1)],
        &[(None, 1), (Some("1"), 2), (Some("2"), 1)],
    ];
    for answers in cases {
        let server = MockServer::start().await;
        mount_whoami(&server).await;
        for &(token, next) in answers {
            let page = Mock::given(method("GET")).and(path(SEARCH_PATH));
            let page = match token {
                Some(t) => page.and(query_param("pageToken", t)),
                None => page.and(query_param_is_missing("pageToken")),
            };
            page.respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "users": [{ "userId": "u-001", "username": "jane@example.com" }],
                "nextPageToken": next
            })))
            .expect(1)
            .mount(&server)
            .await;
        }

        let target = common::test_target("test-profile", &server.uri());
        tokio::time::timeout(
            Duration::from_secs(10),
            run_search(&[target], None, None, None, None, true, OutputFormat::Json),
        )
        .await
        .unwrap_or_else(|_| panic!("the page walk must stop: {answers:?}"))
        .expect("run_search should succeed");
    }
}

/// The API may send IDs as numbers or strings. JSON prints strings, like
/// `cx iam groups list`. Agents output keeps one line per user, so its group
/// IDs share a cell.
#[tokio::test]
async fn search_shows_group_ids_in_every_output() {
    let server = MockServer::start().await;
    mount_whoami(&server).await;
    Mock::given(method("GET"))
        .and(path(SEARCH_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "users": [
                { "userId": "u-many", "groupIds": [11, 12, 13, 14, 15, 16, 17] },
                { "userId": "u-five", "groupIds": ["21", "22", "23", "24", "25"] },
                { "userId": "u-none" },
                { "userId": "u-null", "groupIds": null }
            ]
        })))
        .mount(&server)
        .await;
    let search = |format: &str| {
        let output = cx(&server)
            .args(["iam", "users", "search", "-o", format])
            .output()
            .expect("failed to run cx");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let users: Value = serde_json::from_str(&search("json")).unwrap();
    assert_eq!(
        users[0]["group_ids"],
        json!(["11", "12", "13", "14", "15", "16", "17"])
    );
    assert_eq!(users[1]["group_ids"], json!(["21", "22", "23", "24", "25"]));
    assert_eq!(users[2]["group_ids"], json!([]));
    assert_eq!(users[3]["group_ids"], json!([]));

    let agents = search("agents");
    assert_eq!(agents.lines().count(), 5, "header and 4 rows: {agents}");
    assert!(agents.contains("11 12 13 14 15 16 17"), "{agents}");

    let text = search("text");
    assert!(text.contains("Group IDs"), "{text}");
    assert!(text.contains("11 12 13 14 15 +2 more"), "{text}");
    assert!(text.contains("21 22 23 24 25 "), "{text}");
    assert_eq!(text.matches("more").count(), 1, "{text}");
}
