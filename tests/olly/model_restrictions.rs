//! `cx olly model-restrictions`, driven through the real binary.

use serde_json::{json, Value};
use wiremock::matchers::{any, body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::rules::{cx, server_with_profile, stderr_of_failure, stdout_of};

const BASE: &str = "/api/v2/olly/team-settings/model-access";
const USER: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

async fn mount_lists(server: &MockServer, users: Value, groups: Value) {
    for (scope, rows) in [("users", users), ("groups", groups)] {
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/{scope}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(rows))
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn list_shows_only_users_and_groups_with_a_rule() {
    let (server, home) = server_with_profile().await;
    let exempt = json!({"user_id": USER, "email": "a@example.com", "rule": {"blocked_tiers": []}});
    let blocked = json!({"group_id": 8, "group_name": "Support", "rule": {"blocked_tiers": ["balanced", "deep"]}});
    // The API sends a number, `cx iam` prints strings.
    let mut printed = blocked.clone();
    printed["group_id"] = json!("8");
    mount_lists(
        &server,
        json!([exempt, {"user_id": OTHER, "email": "b@example.com", "rule": null}]),
        json!([blocked, {"group_id": 9, "group_name": "Sales", "rule": null}]),
    )
    .await;

    let args = ["olly", "model-restrictions", "list"];
    let json_out = stdout_of(cx(&home).args(args).args(["-o", "json"]));
    assert_eq!(
        serde_json::from_str::<Value>(&json_out).unwrap(),
        json!({"users": [exempt], "groups": [printed]})
    );

    for format in ["text", "toon"] {
        let out = stdout_of(cx(&home).args(args).args(["-o", format]));
        for expected in [USER, "a@example.com", "Support", "balanced"] {
            assert!(out.contains(expected), "missing {expected}: {out}");
        }
        for absent in ["b@example.com", "Sales"] {
            assert!(!out.contains(absent), "unexpected {absent}: {out}");
        }
    }
    let text = stdout_of(cx(&home).args(args));
    assert!(text.contains("none (every model allowed)"), "{text}");
    assert!(text.contains("balanced, deep"), "{text}");
}

#[tokio::test]
async fn list_of_a_team_without_rules_is_empty() {
    let (server, home) = server_with_profile().await;
    mount_lists(
        &server,
        json!([{"user_id": USER, "email": "a@example.com", "rule": null}]),
        json!([]),
    )
    .await;

    let args = ["olly", "model-restrictions", "list"];
    let text = stdout_of(cx(&home).args(args));
    assert!(text.contains("No model restrictions found"), "{text}");
    let json_out = stdout_of(cx(&home).args(args).args(["-o", "json"]));
    assert_eq!(
        serde_json::from_str::<Value>(&json_out).unwrap(),
        json!({"users": [], "groups": []})
    );
}

#[tokio::test]
async fn set_puts_the_tiers_and_prints_the_saved_rule() {
    let (server, home) = server_with_profile().await;
    // The API sorts the tiers.
    let saved = json!({"blocked_tiers": ["balanced", "deep"]});
    Mock::given(method("PUT"))
        .and(path(format!("{BASE}/groups/8")))
        .and(body_json(json!({"blocked_tiers": ["deep", "balanced"]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(&saved))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{BASE}/users/{USER}")))
        .and(body_json(json!({"blocked_tiers": []})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"blocked_tiers": []})))
        .expect(1)
        .mount(&server)
        .await;

    let set = ["olly", "model-restrictions", "set", "--yes", "-o", "json"];
    let group = stdout_of(
        cx(&home)
            .args(set)
            .args(["--group", "8", "--block", "deep,balanced"]),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&group).unwrap(),
        json!({"scope": "groups", "id": "8", "rule": saved})
    );
    let user = stdout_of(cx(&home).args(set).args(["--user", USER, "--allow-all"]));
    assert_eq!(
        serde_json::from_str::<Value>(&user).unwrap(),
        json!({"scope": "users", "id": USER, "rule": {"blocked_tiers": []}})
    );
}

/// A user's rule can unblock what their groups block, so an admin must see it.
#[tokio::test]
async fn setting_a_users_rule_says_that_it_replaces_their_groups_rules() {
    let (server, home) = server_with_profile().await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"blocked_tiers": ["deep"]})))
        .mount(&server)
        .await;

    for (subject, is_user) in [(["--user", USER], true), (["--group", "8"], false)] {
        let output = cx(&home)
            .args(["olly", "model-restrictions", "set", "--block", "deep"])
            .args(["--yes"])
            .args(subject)
            .output()
            .expect("cx must run");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(stderr.contains("now blocks: deep"), "{stderr}");
        for warning in [
            "It replaces any rules from their groups.",
            "their groups' rules no longer apply to them",
        ] {
            assert_eq!(stderr.contains(warning), is_user, "{stderr}");
        }
    }
}

#[tokio::test]
async fn delete_does_not_claim_that_a_rule_existed() {
    let (server, home) = server_with_profile().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{BASE}/groups/8")))
        .respond_with(ResponseTemplate::new(204))
        .expect(2)
        .mount(&server)
        .await;

    let args = [
        "olly",
        "model-restrictions",
        "delete",
        "--group",
        "8",
        "--yes",
    ];
    let output = cx(&home).args(args).output().expect("cx must run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("No model restriction on group 8 now."),
        "{stderr}"
    );
    let json_out = stdout_of(cx(&home).args(args).args(["-o", "json"]));
    assert_eq!(
        serde_json::from_str::<Value>(&json_out).unwrap(),
        json!({"scope": "groups", "id": "8", "rule": null})
    );
}

#[tokio::test]
async fn every_command_links_to_the_page() {
    let (server, home) = server_with_profile().await;
    let profile = home.join(".cx/profiles/default.toml");
    let config = std::fs::read_to_string(&profile).unwrap();
    std::fs::write(
        &profile,
        config + "console_url = \"https://team.example.com\"\n",
    )
    .unwrap();
    mount_lists(&server, json!([]), json!([])).await;
    Mock::given(method("PUT"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"blocked_tiers": ["deep"]})))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    for args in [
        &["list"][..],
        &["set", "--group", "8", "--block", "deep", "--yes"],
        &["delete", "--group", "8", "--yes"],
    ] {
        let output = cx(&home)
            .args(["olly", "model-restrictions"])
            .args(args)
            .output()
            .expect("cx must run");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("https://team.example.com/olly/usage-management/model-restrictions"),
            "{args:?}: {stderr}"
        );
    }
}

#[tokio::test]
async fn invalid_or_unconfirmed_writes_send_no_request() {
    let (server, home) = server_with_profile().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;

    let cases: &[(&[&str], &str)] = &[
        (
            &["delete", "--user", "a@example.com", "--yes"],
            "cx iam users search",
        ),
        (
            &["delete", "--user", "../groups/8", "--yes"],
            "not a user ID",
        ),
        (
            &["delete", "--group", "Support", "--yes"],
            "cx iam groups list",
        ),
        (&["delete", "--yes"], "--user"),
        (
            &["delete", "--user", USER, "--group", "8", "--yes"],
            "cannot be used with",
        ),
        (
            &["set", "--group", "8", "--allow-all", "--yes"],
            "cannot be used with",
        ),
        (&["set", "--group", "8", "--yes"], "--block"),
        (
            &["set", "--group", "8", "--block", "rapid", "--yes"],
            "invalid value",
        ),
        (&["set", "--group", "8", "--block", "deep"], "--yes"),
        (&["delete", "--group", "8"], "--yes"),
        (
            &[
                "set",
                "--group",
                "8",
                "--block",
                "deep",
                "--yes",
                "--read-only",
            ],
            "read-only",
        ),
        (
            &["delete", "--group", "8", "--yes", "--read-only"],
            "read-only",
        ),
    ];
    for (args, expected) in cases {
        let stderr = stderr_of_failure(cx(&home).args(["olly", "model-restrictions"]).args(*args));
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
    }
}

/// Their groups can still block tiers, so it must not read as "no restriction".
#[tokio::test]
async fn deleting_a_users_rule_says_that_their_groups_rules_apply() {
    let (server, home) = server_with_profile().await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;

    let output = cx(&home)
        .args([
            "olly",
            "model-restrictions",
            "delete",
            "--user",
            USER,
            "--yes",
        ])
        .output()
        .expect("cx must run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("has no own rule now; the rules of their groups apply to them."),
        "{stderr}"
    );
    assert!(!stderr.contains("No model restriction"), "{stderr}");
}

#[tokio::test]
async fn a_403_says_which_permission_and_how_to_get_it() {
    let (server, home) = server_with_profile().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    for args in [
        &["list"][..],
        &["set", "--group", "8", "--block", "deep", "--yes"],
        &["delete", "--group", "8", "--yes"],
    ] {
        let stderr = stderr_of_failure(cx(&home).args(["olly", "model-restrictions"]).args(args));
        for expected in ["team-ai-settings:Manage", "cx profiles add --oauth"] {
            assert!(stderr.contains(expected), "{args:?}: {stderr}");
        }
    }
}
