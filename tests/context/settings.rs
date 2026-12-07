use serde_json::json;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::fixture::{cx, request_count, run, stderr, stdout, Home};

const SETTINGS_PATH: &str = "/mgmt/api/v1/agent-context/settings";

#[tokio::test]
async fn settings_get_text_json_toon() {
    let response = json!({
        "enabled": false, "available": true,
        "updated_at": null, "updated_by": null,
    });
    for format in ["text", "json", "toon"] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(SETTINGS_PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(response.clone()))
            .expect(1)
            .mount(&server)
            .await;
        let home = Home::new();
        let output = run(&home, &server, format, &["context", "settings", "get"]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let out = stdout(&output);
        match format {
            "text" => {
                assert!(out.contains("Agent context is disabled for this team."));
                assert!(out.contains("cx context settings update --enabled true"));
            }
            "json" => {
                let value: serde_json::Value = serde_json::from_str(&out).unwrap();
                assert_eq!(
                    value,
                    json!({ "enabled": false, "updated_at": null, "updated_by": null })
                );
            }
            _ => {
                assert!(out.lines().any(|l| l.trim() == "enabled: false"), "{out}");
                assert!(!out.contains("available"), "{out}");
            }
        }
    }
}

#[tokio::test]
async fn settings_update_sends_the_value_and_prints_the_result() {
    for enabled in [true, false] {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path(SETTINGS_PATH))
            .and(body_json(json!({ "enabled": enabled })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "enabled": enabled,
                "available": true,
                "updated_at": "2026-12-07T10:11:12.345Z",
                "updated_by": { "user_id": "u-1", "name": "Dana", "credential": "user_token" },
            })))
            .expect(1)
            .mount(&server)
            .await;
        let home = Home::new();
        let value = enabled.to_string();
        let output = run(
            &home,
            &server,
            "text",
            &[
                "--yes",
                "context",
                "settings",
                "update",
                "--enabled",
                &value,
            ],
        );
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let out = stdout(&output);
        let state = if enabled { "is enabled" } else { "is disabled" };
        assert!(out.contains(state), "{out}");
        assert!(
            out.contains("Last changed 2026-12-07T10:11:12.345Z by Dana."),
            "{out}"
        );
    }
}

#[tokio::test]
async fn settings_update_without_yes_sends_nothing() {
    let server = MockServer::start().await;
    let home = Home::new();
    let output = run(
        &home,
        &server,
        "text",
        &["context", "settings", "update", "--enabled", "true"],
    );
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    assert!(stderr(&output).contains("--yes"), "{output:?}");
    assert_eq!(request_count(&server).await, 0);
}

#[tokio::test]
async fn settings_update_needs_a_value() {
    let server = MockServer::start().await;
    let home = Home::new();
    for args in [
        &["--yes", "context", "settings", "update"][..],
        &[
            "--yes",
            "context",
            "settings",
            "update",
            "--enabled",
            "maybe",
        ][..],
    ] {
        let output = run(&home, &server, "text", args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    }
    assert_eq!(request_count(&server).await, 0);
}

#[tokio::test]
async fn a_label_over_a_read_only_and_a_writable_profile_sends_nothing() {
    let server = MockServer::start().await;
    let home = Home::new();
    home.write_profile_with(
        "staging",
        &server.uri(),
        "read_only = true\nlabels = [\"all\"]\n",
    );
    home.write_profile_with("prod", &server.uri(), "labels = [\"all\"]\n");
    let output = cx(&home, false)
        .args(["--label", "all", "--yes", "-o", "text"])
        .args(["context", "settings", "update", "--enabled", "false"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr(&output).contains("cx context does not support multi-profile"),
        "{output:?}"
    );
    assert_eq!(request_count(&server).await, 0);
}

#[tokio::test]
async fn settings_update_is_blocked_in_read_only_mode() {
    let server = MockServer::start().await;
    let home = Home::new();
    let output = run(
        &home,
        &server,
        "text",
        &[
            "--read-only",
            "--yes",
            "context",
            "settings",
            "update",
            "--enabled",
            "true",
        ],
    );
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    assert!(stderr(&output).contains("read-only"), "{output:?}");
    assert_eq!(request_count(&server).await, 0);
}

#[tokio::test]
async fn settings_get_does_not_say_why_the_feature_is_off() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(SETTINGS_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "enabled": false, "available": false,
            "updated_at": null, "updated_by": null,
        })))
        .mount(&server)
        .await;
    let home = Home::new();
    for format in ["text", "json", "toon"] {
        let output = run(&home, &server, format, &["context", "settings", "get"]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let out = stdout(&output);
        assert!(!out.contains("available"), "{format}: {out}");
        assert!(!out.contains("Coralogix"), "{format}: {out}");
        assert!(!out.contains("settings update"), "{format}: {out}");
    }
    let text = stdout(&run(
        &home,
        &server,
        "text",
        &["context", "settings", "get"],
    ));
    assert_eq!(text.trim(), "Agent context is disabled for this team.");
}

#[tokio::test]
async fn settings_update_on_a_team_that_cannot_have_the_feature_says_not_available() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(SETTINGS_PATH))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "code": "not_available",
            "message": "agent context is not available for this team",
        })))
        .expect(1)
        .mount(&server)
        .await;
    let home = Home::new();
    let output = run(
        &home,
        &server,
        "text",
        &[
            "--yes",
            "context",
            "settings",
            "update",
            "--enabled",
            "true",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr(&output)
            .contains("Agent context is not available for this team. Contact Coralogix support"),
        "{output:?}"
    );
    assert!(stdout(&output).is_empty());
}

#[tokio::test]
async fn a_service_without_settings_routes_is_reported_as_such() {
    let server = MockServer::start().await;
    Mock::given(path(SETTINGS_PATH))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({ "code": "not_found", "message": "no such route" })),
        )
        .mount(&server)
        .await;
    let home = Home::new();
    let output = run(&home, &server, "text", &["context", "settings", "get"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr(&output).contains("Agent context settings are not available in this environment"),
        "{output:?}"
    );
}
