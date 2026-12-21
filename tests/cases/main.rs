#[path = "../common/mod.rs"]
mod common;

use serde_json::json;
use wiremock::matchers::{
    body_json, body_partial_json, method, path, query_param, query_param_is_missing,
};
use wiremock::{Mock, MockServer, ResponseTemplate};

use coralogix_cli::commands::cases::{
    run_acknowledge, run_assign, run_clear_priority, run_close, run_comment, run_create,
    run_deep_links, run_event_get, run_events_list, run_get, run_linked, run_mute,
    run_notifications, run_resolve, run_set_parent, run_set_priority, run_unassign, run_unlink,
    run_unmute, run_update, CreateCaseArgs,
};
use coralogix_cli::config::OutputFormat;

#[tokio::test]
async fn links_reads_the_case_deep_links() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-383/deep-links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deepLinks": { "detail": "https://team.app.eu2.coralogix.com/cases?id=c1" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_deep_links(&targets, "CASE-383", OutputFormat::Json)
        .await
        .expect("run_deep_links should succeed");
}

#[tokio::test]
async fn links_renders_text_and_toon() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-383/deep-links"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deepLinks": {
                "detail": "https://team.app.eu2.coralogix.com/cases?id=c1",
                "alertIndicators": {
                    "ind-1": {
                        "alertDef": "https://team.app.eu2.coralogix.com/alerts/a1",
                        "logs": { "logs": "https://team.app.eu2.coralogix.com/logs?q=1" }
                    }
                },
                "impactedEntities": [
                    { "entity": { "service": { "name": "checkout" } }, "url": "https://team.app.eu2.coralogix.com/apm/checkout" }
                ]
            }
        })))
        .expect(2)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_deep_links(&targets, "CASE-383", OutputFormat::Text)
        .await
        .expect("text output should succeed");
    run_deep_links(&targets, "CASE-383", OutputFormat::Toon)
        .await
        .expect("toon output should succeed");
}

#[tokio::test]
async fn get_case_by_id() {
    let server = MockServer::start().await;

    let body = json!({
        "case": {
            "id": "3f166e9f-3c88-4af2-b52e-138f339dab3e",
            "title": "Database outage investigation",
            "status": "CASE_STATUS_ACKNOWLEDGED",
            "priority": "CASE_PRIORITY_P2",
            "category": "CASE_CATEGORY_AVAILABILITY",
            "createTime": "2025-09-22T10:30:00Z"
        }
    });

    Mock::given(method("GET"))
        .and(path(
            "/mgmt/openapi/5/cases/cases/v1/3f166e9f-3c88-4af2-b52e-138f339dab3e",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_get(
        &targets,
        "3f166e9f-3c88-4af2-b52e-138f339dab3e",
        OutputFormat::Json,
    )
    .await
    .expect("run_get should succeed");
}

#[tokio::test]
async fn assign_case_posts_user_id() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/assigned/v1/case-1"))
        .and(body_partial_json(json!({
            "assignee": { "userId": "user-1" }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_assign(&targets, "case-1", "user-1", OutputFormat::Json)
        .await
        .expect("run_assign should succeed");
}

#[tokio::test]
async fn unassign_case_calls_delete() {
    let server = MockServer::start().await;

    Mock::given(method("DELETE"))
        .and(path("/mgmt/openapi/5/cases/assigned/v1/case-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_unassign(&targets, "case-1", OutputFormat::Json)
        .await
        .expect("run_unassign should succeed");
}

#[tokio::test]
async fn acknowledge_case_calls_put() {
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/mgmt/openapi/5/cases/acknowledged/v1/case-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_acknowledge(&targets, "case-1", OutputFormat::Json)
        .await
        .expect("run_acknowledge should succeed");
}

#[tokio::test]
async fn resolve_case_includes_reason() {
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/mgmt/openapi/5/cases/resolved/v1/case-1"))
        .and(body_partial_json(json!({"reason": "False alarm"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_resolve(&targets, "case-1", Some("False alarm"), OutputFormat::Json)
        .await
        .expect("run_resolve should succeed");
}

#[tokio::test]
async fn close_case_posts() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/closed/v1/case-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_close(&targets, "case-1", OutputFormat::Json)
        .await
        .expect("run_close should succeed");
}

#[tokio::test]
async fn set_priority_normalizes_shorthand() {
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/mgmt/openapi/5/cases/priority-override/v1/case-1"))
        .and(body_partial_json(json!({"priority": "CASE_PRIORITY_P1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_set_priority(&targets, "case-1", "P1", OutputFormat::Json)
        .await
        .expect("run_set_priority should succeed");
}

#[tokio::test]
async fn clear_priority_calls_delete() {
    let server = MockServer::start().await;

    Mock::given(method("DELETE"))
        .and(path("/mgmt/openapi/5/cases/priority-override/v1/case-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_clear_priority(&targets, "case-1", OutputFormat::Json)
        .await
        .expect("run_clear_priority should succeed");
}

#[tokio::test]
async fn update_case_sends_fields_directly() {
    let server = MockServer::start().await;

    // The endpoint takes the updatable fields as the body directly — wrapping
    // them in a `patch` envelope makes the server reject the request as proto
    // with an unknown `patch` field.
    Mock::given(method("PUT"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/case-1"))
        .and(body_partial_json(json!({
            "title": "New title"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-1" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_update(
        &targets,
        "case-1",
        Some("New title"),
        None,
        None,
        OutputFormat::Json,
    )
    .await
    .expect("run_update should succeed");
}

#[tokio::test]
async fn update_case_sends_description() {
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-7"))
        .and(body_json(json!({
            "description": "Root cause: deploy v4.12, rolled back."
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"case": { "id": "case-7" }})))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_update(
        &targets,
        "CASE-7",
        None,
        None,
        Some("Root cause: deploy v4.12, rolled back."),
        OutputFormat::Json,
    )
    .await
    .expect("run_update should succeed");
}

#[tokio::test]
async fn update_case_requires_at_least_one_field() {
    let target = common::test_target("test-profile", "http://localhost:0");
    let targets = vec![target];

    let result = run_update(&targets, "case-1", None, None, None, OutputFormat::Json).await;
    assert!(result.is_err(), "expected update without fields to error");
}

#[tokio::test]
async fn comment_posts_text_to_nested_path() {
    let server = MockServer::start().await;

    // POST /cases/cases/v1/{id}/comments with the comment as the `text` field.
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/case-1/comments"))
        .and(body_partial_json(json!({ "text": "Investigating" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "event": {
                "eventId": "evt-1",
                "eventData": { "comment": { "unsafeText": "Investigating", "attachments": [] } }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_comment(&targets, "case-1", "Investigating", OutputFormat::Json)
        .await
        .expect("run_comment should succeed");
}

#[tokio::test]
async fn events_list_calls_nested_path() {
    let server = MockServer::start().await;

    let body = json!({
        "events": [
            {
                "id": "evt-1",
                "type": "EVENT_TYPE_STATUS_CHANGE",
                "createTime": "2025-09-22T11:00:00Z"
            },
            {
                "id": "evt-2",
                "type": "EVENT_TYPE_COMMENT"
            }
        ]
    });

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/case-1/events"))
        .and(query_param_is_missing("includeChildrenEvents"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_events_list(&targets, "case-1", false, OutputFormat::Json)
        .await
        .expect("run_events_list should succeed");
}

#[tokio::test]
async fn events_list_include_children_sends_query_param() {
    let server = MockServer::start().await;

    let body = json!({
        "events": [
            {
                "id": "evt-1",
                "caseId": "parent-1",
                "eventData": { "comment": { "unsafeText": "on parent" } }
            },
            {
                "id": "evt-2",
                "caseId": "child-1",
                "eventData": { "comment": { "unsafeText": "on child" } }
            }
        ]
    });

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/parent-1/events"))
        .and(query_param("includeChildrenEvents", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&body))
        .expect(2)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_events_list(&targets, "parent-1", true, OutputFormat::Json)
        .await
        .expect("run_events_list should succeed");
    run_events_list(&targets, "parent-1", true, OutputFormat::Text)
        .await
        .expect("run_events_list should render text with case IDs");
}

#[tokio::test]
async fn events_list_resolves_user_ids_to_emails() {
    let server = MockServer::start().await;

    // Directory resolution: whoami -> team id -> paginated user search.
    Mock::given(method("GET"))
        .and(path("/identity/whoami"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "team_id": 53623
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/teams/v2/53623/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "users": [{ "userId": "uid-alice", "username": "alice@example.com" }],
            "totalCount": 1
        })))
        .expect(1)
        .mount(&server)
        .await;

    // An "assigned" event referencing the known user (in actor + payload).
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/case-1/events"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "events": [
                {
                    "id": "evt-1",
                    "actor": { "user": { "userId": "uid-alice" } },
                    "eventData": { "assigned": { "assigneeUserId": "uid-alice" } }
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_events_list(&targets, "case-1", false, OutputFormat::Json)
        .await
        .expect("run_events_list should resolve user IDs without error");
}

#[tokio::test]
async fn event_get_calls_events_path() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/events/v1/evt-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "event": { "id": "evt-1", "type": "EVENT_TYPE_COMMENT" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_event_get(&targets, "evt-1", OutputFormat::Json)
        .await
        .expect("run_event_get should succeed");
}

#[tokio::test]
async fn notifications_lists_deliveries_for_cases() {
    let server = MockServer::start().await;

    // UUID inputs are passed straight through with no resolution round-trip.
    let uuid_1 = "11111111-1111-4111-8111-111111111111";
    let uuid_2 = "22222222-2222-4222-8222-222222222222";

    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/notifications/v1/deliveries"))
        .and(body_partial_json(json!({
            "caseIds": [uuid_1, uuid_2]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deliveriesByCase": {
                uuid_1: {
                    "notificationDeliveries": [{
                        "timestamp": "2026-06-08T20:15:07Z",
                        "attempted": {
                            "router": { "routerName": "yansa" },
                            "attempts": [{
                                "connector": {
                                    "connectorType": "CONNECTOR_TYPE_SLACK",
                                    "connectorName": "Olly Slack"
                                },
                                "outcome": { "success": { "evidenceUrl": "https://slack/x" } }
                            }]
                        }
                    }]
                },
                uuid_2: {
                    "notificationDeliveries": [{
                        "timestamp": "2026-06-08T20:13:50Z",
                        "noRouterMatched": {}
                    }]
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    let ids = vec![uuid_1.to_string(), uuid_2.to_string()];
    run_notifications(&targets, &ids, OutputFormat::Text)
        .await
        .expect("run_notifications should succeed");
}

#[tokio::test]
async fn notifications_accepts_readable_case_id_directly() {
    let server = MockServer::start().await;

    // The deliveries endpoint accepts readable IDs directly — no GET on the
    // case to resolve a UUID first.
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/notifications/v1/deliveries"))
        .and(body_partial_json(json!({
            "caseIds": ["CASE-764019"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "deliveriesByCase": {
                "CASE-764019": {
                    "notificationDeliveries": [
                        { "connectorType": "CONNECTOR_TYPE_SLACK", "status": "DELIVERED" }
                    ]
                }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    let ids = vec!["CASE-764019".to_string()];
    run_notifications(&targets, &ids, OutputFormat::Json)
        .await
        .expect("run_notifications should accept readable IDs directly");
}

#[tokio::test]
async fn assign_case_resolves_email_to_user_id() {
    let server = MockServer::start().await;

    // The team ID is resolved from /identity/whoami before the users search.
    Mock::given(method("GET"))
        .and(path("/identity/whoami"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "team_id": 53623,
            "team_name": "cases",
            "user_name": "bot@coralogix.com"
        })))
        .mount(&server)
        .await;

    // Then the paginated team-users search resolves the email to a user ID.
    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/aaa/teams/v2/53623/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "users": [
                { "userId": "uid-alice", "username": "alice@example.com" },
                { "userId": "uid-bob", "username": "bob@example.com" }
            ],
            "totalCount": 2
        })))
        .mount(&server)
        .await;

    // Then the assign call uses the resolved user ID, not the email.
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/assigned/v1/case-1"))
        .and(body_partial_json(json!({
            "assignee": { "userId": "uid-alice" }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "case": { "id": "case-1", "assignee": { "userId": "uid-alice" } }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    run_assign(&targets, "case-1", "alice@example.com", OutputFormat::Json)
        .await
        .expect("run_assign with email should succeed");
}

#[tokio::test]
async fn create_case_posts_normalized_body() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/cases/create/v1"))
        .and(body_partial_json(json!({
            "title": "Payments latency",
            "description": "p99 up 3x since 10:00 UTC",
            "priority": "CASE_PRIORITY_P2",
            "labels": [{ "key": "routing.team", "value": "payments" }],
            "assignee": { "userId": "user-1" },
            "status": "CASE_STATUS_ACKNOWLEDGED"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "case": {
                "id": "3f166e9f-3c88-4af2-b52e-138f339dab3e",
                "readableId": "CASE-7",
                "title": "Payments latency",
                "status": "CASE_STATUS_ACKNOWLEDGED",
                "priority": "CASE_PRIORITY_P2"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];
    let labels = vec!["routing.team=payments".to_string()];

    run_create(
        &targets,
        &CreateCaseArgs {
            title: "Payments latency",
            description: "p99 up 3x since 10:00 UTC",
            priority: "P2",
            labels: &labels,
            assignee: Some("user-1"),
            status: Some("acknowledged"),
        },
        OutputFormat::Json,
    )
    .await
    .expect("run_create should succeed");
}

#[tokio::test]
async fn create_case_rejects_invalid_priority_without_calling_api() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let target = common::test_target("test-profile", &server.uri());
    let targets = vec![target];

    let err = run_create(
        &targets,
        &CreateCaseArgs {
            title: "t",
            description: "d",
            priority: "CRITICAL",
            labels: &[],
            assignee: None,
            status: None,
        },
        OutputFormat::Json,
    )
    .await
    .expect_err("invalid priority should fail");
    assert!(err.to_string().contains("invalid priority"));
}

const PARENT_UUID: &str = "11111111-2222-4333-8444-555555555555";

#[tokio::test]
async fn mute_puts_and_accepts_an_empty_response() {
    let server = MockServer::start().await;

    Mock::given(method("PUT"))
        .and(path("/mgmt/openapi/5/cases/muted/v1/CASE-390"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_mute(&targets, "CASE-390", OutputFormat::Json)
        .await
        .expect("run_mute should succeed on 204");
}

#[tokio::test]
async fn unmute_calls_delete() {
    let server = MockServer::start().await;

    Mock::given(method("DELETE"))
        .and(path("/mgmt/openapi/5/cases/muted/v1/CASE-390"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_unmute(&targets, "CASE-390", OutputFormat::Json)
        .await
        .expect("run_unmute should succeed");
}

#[tokio::test]
async fn set_parent_resolves_a_readable_parent_to_its_uuid() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-383"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"case": { "id": PARENT_UUID }})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-390/linked-cases"))
        .and(body_json(json!({
            "targetCaseId": PARENT_UUID,
            "linkAs": "LINKED_CASE_RELATIONSHIP_CHILD",
            "muteChild": true
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_set_parent(&targets, "CASE-390", "CASE-383", true, OutputFormat::Json)
        .await
        .expect("run_set_parent should succeed");
}

#[tokio::test]
async fn set_parent_passes_a_uuid_parent_through() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path(format!(
            "/mgmt/openapi/5/cases/cases/v1/{PARENT_UUID}"
        )))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-390/linked-cases"))
        .and(body_partial_json(json!({
            "targetCaseId": PARENT_UUID,
            "muteChild": false
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_set_parent(&targets, "CASE-390", PARENT_UUID, false, OutputFormat::Json)
        .await
        .expect("run_set_parent should succeed");
}

#[tokio::test]
async fn unlink_deletes_the_link_to_the_resolved_case() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-383"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"case": { "id": PARENT_UUID }})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!(
            "/mgmt/openapi/5/cases/cases/v1/CASE-390/linked-cases/{PARENT_UUID}"
        )))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_unlink(&targets, "CASE-390", "CASE-383", OutputFormat::Json)
        .await
        .expect("run_unlink should succeed");
}

#[tokio::test]
async fn linked_reads_the_linked_cases() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/mgmt/openapi/5/cases/cases/v1/CASE-383/linked-cases"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "linkedCases": {
                "children": { "cases": [{ "id": "c1", "readableId": "CASE-390" }] }
            },
            "pbacTruncated": false
        })))
        .expect(2)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_linked(&targets, "CASE-383", OutputFormat::Json)
        .await
        .expect("run_linked should succeed");
    run_linked(&targets, "CASE-383", OutputFormat::Text)
        .await
        .expect("run_linked text output should succeed");
}

#[tokio::test]
async fn create_re_reads_the_case_until_its_readable_id_is_assigned() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/mgmt/openapi/5/cases/cases/create/v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "case": { "id": PARENT_UUID, "title": "Payments latency" }
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/mgmt/openapi/5/cases/cases/v1/{PARENT_UUID}"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "case": { "id": PARENT_UUID, "readableId": "CASE-8" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];

    run_create(
        &targets,
        &CreateCaseArgs {
            title: "Payments latency",
            description: "p99 up 3x since 10:00 UTC",
            priority: "P2",
            labels: &[],
            assignee: None,
            status: None,
        },
        OutputFormat::Json,
    )
    .await
    .expect("run_create should succeed");
}

#[tokio::test]
async fn create_rejects_an_overlong_description_without_calling_api() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let targets = vec![common::test_target("test-profile", &server.uri())];
    let description = "x".repeat(10_001);

    let err = run_create(
        &targets,
        &CreateCaseArgs {
            title: "t",
            description: &description,
            priority: "P2",
            labels: &[],
            assignee: None,
            status: None,
        },
        OutputFormat::Json,
    )
    .await
    .expect_err("an overlong description must be rejected");
    assert!(err.to_string().contains("at most 10000 characters"));
}
