#[path = "../common/mod.rs"]
mod common;

use std::time::Duration;

use serde_json::json;
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::team_groups::api::TeamGroupsApi;
use coralogix_cli::commands::team_groups::{run_list, run_users};
use coralogix_cli::config::OutputFormat;

#[tokio::test]
async fn list_team_groups_from_mock() {
    let server = MockServer::start().await;

    let body = json!({
        "groups": [
            { "groupId": "grp-001", "name": "Engineering", "membersCount": 15, "description": "Eng team" }
        ]
    });

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/team-groups/v2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_list(&[target], None, OutputFormat::Json)
        .await
        .expect("run_list should succeed");
}

#[tokio::test]
async fn list_group_users_uses_v5_path() {
    let server = MockServer::start().await;

    let body = json!({
        "users": [
            { "userId": "uid-001", "username": "alice@example.com" }
        ],
        "totalCount": 1
    });

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/aaa/team-groups/v2/grp-001/users/list",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    run_users(&[target], "grp-001", None, OutputFormat::Json)
        .await
        .expect("run_users should succeed");
}

const GROUPS_PATH: &str = "/mgmt/openapi/5/aaa/team-groups/v2";
const USERS_PATH: &str = "/mgmt/openapi/5/aaa/team-groups/v2/grp-001/users/list";

/// Mounts one page per entry. Each entry maps the request's pageToken
/// (None = first page) to the body the server answers with.
async fn mount_pages(
    server: &MockServer,
    route: &str,
    pages: Vec<(Option<&str>, serde_json::Value)>,
) {
    for (token, body) in pages {
        let page = Mock::given(method("GET")).and(path(route));
        let page = match token {
            Some(t) => page.and(query_param("pageToken", t)),
            None => page.and(query_param_is_missing("pageToken")),
        };
        page.respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn list_team_groups_walks_every_page() {
    let server = MockServer::start().await;
    mount_pages(
        &server,
        GROUPS_PATH,
        vec![
            (None, json!({ "groups": [{ "groupId": 1, "name": "a" }], "nextPageToken": "t1", "totalCount": 3 })),
            (Some("t1"), json!({ "groups": [{ "groupId": 2, "name": "b" }], "nextPageToken": "t2", "totalCount": 3 })),
            (Some("t2"), json!({ "groups": [{ "groupId": 3, "name": "c" }], "totalCount": 3 })),
        ],
    )
    .await;

    let target = common::test_target("test-profile", &server.uri());
    let groups = TeamGroupsApi::new(&target.client)
        .list_all(None)
        .await
        .expect("list_all should succeed");
    let ids: Vec<_> = groups.iter().map(|g| g.group_id.clone().unwrap()).collect();
    assert_eq!(ids, ["1", "2", "3"]);
}

/// The command runners must walk every page too, not only the API helpers.
/// Each mounted page `.expect(1)`s, so a runner that stops after page one fails.
#[tokio::test]
async fn run_list_and_run_users_walk_every_page() {
    let server = MockServer::start().await;
    mount_pages(
        &server,
        GROUPS_PATH,
        vec![
            (
                None,
                json!({ "groups": [{ "groupId": 1, "name": "a" }], "nextPageToken": "t1" }),
            ),
            (
                Some("t1"),
                json!({ "groups": [{ "groupId": 2, "name": "b" }] }),
            ),
        ],
    )
    .await;
    mount_pages(
        &server,
        USERS_PATH,
        vec![
            (
                None,
                json!({ "users": [{ "userId": "u-1" }], "nextPageToken": "t1" }),
            ),
            (Some("t1"), json!({ "users": [{ "userId": "u-2" }] })),
        ],
    )
    .await;

    let target = common::test_target("test-profile", &server.uri());
    run_list(std::slice::from_ref(&target), None, OutputFormat::Json)
        .await
        .expect("run_list should succeed");
    run_users(&[target], "grp-001", None, OutputFormat::Json)
        .await
        .expect("run_users should succeed");
}

/// `--page-size` is sent as `pageSize` on every page, including follow-ups.
#[tokio::test]
async fn page_size_is_sent_on_every_page() {
    let server = MockServer::start().await;
    for route in [GROUPS_PATH, USERS_PATH] {
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param("pageSize", "1"))
            .and(query_param_is_missing("pageToken"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "groups": [{ "groupId": 1 }], "users": [{ "userId": "u-1" }], "nextPageToken": "t1" }),
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(route))
            .and(query_param("pageSize", "1"))
            .and(query_param("pageToken", "t1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
    }

    let target = common::test_target("test-profile", &server.uri());
    let api = TeamGroupsApi::new(&target.client);
    let groups = api
        .list_all(Some(1))
        .await
        .expect("list_all should succeed");
    assert_eq!(groups.len(), 1);
    let users = api
        .get_all_users("grp-001", Some(1))
        .await
        .expect("get_all_users should succeed");
    assert_eq!(users.len(), 1);
}

#[tokio::test]
async fn list_group_users_walks_every_page() {
    let server = MockServer::start().await;
    mount_pages(
        &server,
        USERS_PATH,
        vec![
            (
                None,
                json!({ "users": [{ "userId": "u-1" }], "nextPageToken": "t1", "totalCount": 2 }),
            ),
            (
                Some("t1"),
                json!({ "users": [{ "userId": "u-2" }], "nextPageToken": "", "totalCount": 2 }),
            ),
        ],
    )
    .await;

    let target = common::test_target("test-profile", &server.uri());
    let users = TeamGroupsApi::new(&target.client)
        .get_all_users("grp-001", None)
        .await
        .expect("get_all_users should succeed");
    let ids: Vec<_> = users
        .iter()
        .map(|u| u["userId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["u-1", "u-2"]);
}

/// A server that repeats a page token, right away (`t1 → t1`) or later in a
/// cycle (`t1 → t2 → t1`), must not make the walk loop forever.
#[tokio::test]
async fn paging_stops_when_a_page_token_repeats() {
    let cases: [&[(Option<&str>, &str)]; 2] = [
        &[(None, "t1"), (Some("t1"), "t1")],
        &[(None, "t1"), (Some("t1"), "t2"), (Some("t2"), "t1")],
    ];
    for answers in cases {
        let server = MockServer::start().await;
        let groups = answers
            .iter()
            .map(|&(token, next)| {
                (
                    token,
                    json!({ "groups": [{ "groupId": 1 }], "nextPageToken": next }),
                )
            })
            .collect();
        let users = answers
            .iter()
            .map(|&(token, next)| {
                (
                    token,
                    json!({ "users": [{ "userId": "u-1" }], "nextPageToken": next }),
                )
            })
            .collect();
        mount_pages(&server, GROUPS_PATH, groups).await;
        mount_pages(&server, USERS_PATH, users).await;

        let target = common::test_target("test-profile", &server.uri());
        let api = TeamGroupsApi::new(&target.client);
        let walk = async {
            api.list_all(None).await.expect("list_all should succeed");
            api.get_all_users("grp-001", None)
                .await
                .expect("get_all_users should succeed");
        };
        tokio::time::timeout(Duration::from_secs(10), walk)
            .await
            .unwrap_or_else(|_| panic!("the page walk must stop: {answers:?}"));
    }
}
