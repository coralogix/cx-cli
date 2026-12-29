//! `cx olly skills`, driven through the real binary so the flags, the request
//! and the printed output are all covered.

use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::rules::{cx, server_with_profile, stderr_of_failure, stdout_of};

const PERSONAL: &str = "/api/v2/olly/skills/personal";
const TEAM: &str = "/api/v2/olly/skills/team";
const ID: &str = "11111111-1111-4111-8111-111111111111";

fn skill_row(id: &str, name: &str, enabled: bool) -> Value {
    json!({
        "id": id,
        "name": name,
        "description": "Steps for checkout incidents",
        "content": "# Checkout\n1. Check the gateway.",
        "enabled": enabled,
        "created_at": "2026-11-24T11:54:16.594717Z",
        "scope": "personal",
        "manual": false
    })
}

fn content_file(home: &std::path::Path, content: &str) -> String {
    let file = home.join("SKILL.md");
    std::fs::write(&file, content).unwrap();
    file.to_string_lossy().into_owned()
}

/// A server that fails the test if any request reaches it.
async fn no_request_server() -> (MockServer, std::path::PathBuf) {
    let (server, home) = server_with_profile().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    (server, home)
}

#[tokio::test]
async fn list_leaves_the_content_out_unless_it_is_asked_for() {
    let (server, home) = server_with_profile().await;
    let mut row = skill_row(ID, "Checkout runbook", true);
    row["description"] = json!("Steps for checkout incidents. ".repeat(10));
    Mock::given(method("GET"))
        .and(path(PERSONAL))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([row.clone()])))
        .expect(4)
        .mount(&server)
        .await;

    let list = |args: &[&str]| stdout_of(cx(&home).args(["olly", "skills", "list"]).args(args));
    let full = list(&["--include-content", "-o", "json"]);
    assert_eq!(serde_json::from_str::<Value>(&full).unwrap(), json!([row]));

    row.as_object_mut().unwrap().remove("content");
    let short = list(&["-o", "json"]);
    assert_eq!(serde_json::from_str::<Value>(&short).unwrap(), json!([row]));
    let toon = list(&["-o", "toon"]);
    assert!(toon.contains("Checkout runbook"), "{toon}");
    assert!(!toon.contains("Check the gateway"), "no content: {toon}");

    let table = stdout_of(cx(&home).args(["olly", "skills", "list"]));
    for expected in [
        "ID",
        "NAME",
        "ENABLED",
        "DESCRIPTION",
        ID,
        "Checkout runbook",
    ] {
        assert!(table.contains(expected), "missing {expected}: {table}");
    }
    assert!(table.contains('…'), "long description is cut: {table}");
    assert!(!table.contains("Check the gateway"), "no content: {table}");
}

#[tokio::test]
async fn list_team_uses_the_team_path_and_says_so_when_empty() {
    let (server, home) = server_with_profile().await;
    Mock::given(method("GET"))
        .and(path(TEAM))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;

    let output = cx(&home)
        .args(["olly", "skills", "list", "--team"])
        .output()
        .expect("cx must run");
    assert!(output.status.success());
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(all.contains("No team Olly skills found."), "{all}");
}

#[tokio::test]
async fn get_prints_one_skill_and_explains_an_unknown_id() {
    let (server, home) = server_with_profile().await;
    let mut row = skill_row(ID, "Checkout runbook", true);
    row["extension_id"] = json!("okta");
    let missing = "33333333-3333-4333-8333-333333333333";
    Mock::given(method("GET"))
        .and(path(format!("{TEAM}/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(row.clone()))
        .expect(2)
        .mount(&server)
        .await;
    let personal = skill_row(ID, "My runbook", true);
    Mock::given(method("GET"))
        .and(path(format!("{PERSONAL}/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(personal.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{TEAM}/{missing}")))
        .respond_with(
            ResponseTemplate::new(404).set_body_json(json!({"detail": "Resource not found"})),
        )
        .expect(1)
        .mount(&server)
        .await;

    // A read, so --read-only allows it.
    let text = stdout_of(cx(&home).args(["--read-only", "olly", "skills", "get", ID, "--team"]));
    for expected in [
        &format!("ID: {ID}")[..],
        "Name: Checkout runbook",
        "Manual: false",
        "Extension: okta",
        "1. Check the gateway.",
    ] {
        assert!(text.contains(expected), "missing {expected}: {text}");
    }

    let json_out = stdout_of(cx(&home).args(["olly", "skills", "get", ID, "--team", "-o", "json"]));
    assert_eq!(serde_json::from_str::<Value>(&json_out).unwrap(), row);

    let json_out = stdout_of(cx(&home).args(["olly", "skills", "get", ID, "-o", "json"]));
    assert_eq!(serde_json::from_str::<Value>(&json_out).unwrap(), personal);

    let stderr = stderr_of_failure(cx(&home).args(["olly", "skills", "get", missing, "--team"]));
    assert!(
        stderr.contains(&format!(
            "No team Olly skill has ID {missing}. If it is a personal skill, leave out --team"
        )),
        "{stderr}"
    );
}

#[tokio::test]
async fn create_uploads_the_file_content_unchanged_to_the_scope() {
    let (server, home) = server_with_profile().await;
    let content = "# Checkout\n\n1. Check the gateway.\n";
    for base in [PERSONAL, TEAM] {
        Mock::given(method("POST"))
            .and(path(base))
            .and(body_json(json!({
                "name": "Checkout runbook",
                "description": "Steps for checkout incidents",
                "content": content
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(skill_row(
                ID,
                "Checkout runbook",
                true,
            )))
            .expect(1)
            .mount(&server)
            .await;
    }
    let file = content_file(&home, content);
    let fields = [
        "--name",
        "Checkout runbook",
        "--description",
        "Steps for checkout incidents",
    ];

    let output = cx(&home)
        .args(["olly", "skills", "create"])
        .args(fields)
        .args(["--content-file", &file, "--yes"])
        .output()
        .expect("cx must run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!(
            "Created personal Olly skill 'Checkout runbook' ({ID})"
        )),
        "{stderr}"
    );
    assert!(output.stdout.is_empty(), "text mode prints no body");

    // stdin, team scope, JSON output.
    let stdout = stdout_of(
        cx(&home)
            .args(["olly", "skills", "create"])
            .args(fields)
            .args(["--content-file", "-", "--team", "--yes", "-o", "json"])
            .write_stdin(content),
    );
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap()["id"], ID);
}

#[tokio::test]
async fn create_sends_manual_only_with_the_flag() {
    let (server, home) = server_with_profile().await;
    let mut row = skill_row(ID, "Runbook", true);
    row["manual"] = json!(true);
    Mock::given(method("POST"))
        .and(path(PERSONAL))
        .and(body_json(json!({
            "name": "Runbook", "description": "d", "content": "content", "manual": true
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(row.clone()))
        .expect(1)
        .mount(&server)
        .await;
    let file = content_file(&home, "content");
    let stdout = stdout_of(cx(&home).args([
        "olly",
        "skills",
        "create",
        "--name",
        "Runbook",
        "--description",
        "d",
        "--content-file",
        &file,
        "--manual",
        "--yes",
        "-o",
        "json",
    ]));
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap(), row);
}

#[tokio::test]
async fn a_skill_file_fills_the_fields_and_the_flags_win() {
    let (server, home) = server_with_profile().await;
    let text = "---\nname: checkout\ndescription: Steps for checkout\nmetadata:\n  version: 1\n---\n\n# Body\n";
    let row = skill_row(ID, "checkout", true);
    for (verb, at, body) in [
        (
            "POST",
            PERSONAL.to_string(),
            json!({"name": "checkout", "description": "Steps for checkout", "content": "# Body\n"}),
        ),
        (
            "POST",
            TEAM.to_string(),
            json!({"name": "Runbook", "description": "Mine", "content": "# Body\n"}),
        ),
        (
            "PUT",
            format!("{PERSONAL}/{ID}"),
            json!({"name": "Runbook", "description": "Steps for checkout", "content": "# Body\n"}),
        ),
    ] {
        Mock::given(method(verb))
            .and(path(at))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(row.clone()))
            .expect(1)
            .mount(&server)
            .await;
    }
    let file = content_file(&home, text);

    let output = cx(&home)
        .args(["olly", "skills", "create", "--skill-file", &file, "--yes"])
        .output()
        .expect("cx must run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("`metadata`"), "warns: {stderr}");

    stdout_of(
        cx(&home)
            .args(["olly", "skills", "create", "--skill-file", "-", "--team"])
            .args(["--name", "Runbook", "--description", "Mine", "--yes"])
            .args(["-o", "json"])
            .write_stdin(text),
    );
    stdout_of(
        cx(&home)
            .args(["olly", "skills", "update", ID, "--skill-file", &file])
            .args(["--name", "Runbook", "--yes", "-o", "json"]),
    );
}

#[tokio::test]
async fn a_bad_skill_file_fails_before_any_request() {
    let (_server, home) = no_request_server().await;
    for (text, said) in [
        ("# Only a body", "does not start with a frontmatter block"),
        ("---\ndescription: d\n---\nBody", "Pass --name"),
        ("---\nname: x\n---\nBody", "Pass --description"),
        (
            "---\nname: x\ndescription: d\nlicense: MIT\n---\nBody",
            "fields Olly does not support: `license`",
        ),
        (
            "---\nname: run_book\ndescription: d\n---\nBody",
            "Pass --name or --description to replace",
        ),
        ("---\nname: x\ndescription: d\n---\n", "blank"),
    ] {
        let file = content_file(&home, text);
        let stderr = stderr_of_failure(cx(&home).args([
            "olly",
            "skills",
            "create",
            "--skill-file",
            &file,
            "--yes",
        ]));
        assert!(stderr.contains(said), "{text:?}: {stderr}");
    }

    // The two kinds of file cannot be mixed, and one of them is required.
    let file = content_file(&home, "x");
    for args in [
        &["--skill-file", &file, "--content-file", &file][..],
        &["--name", "x", "--description", "d"],
        &["--content-file", &file],
    ] {
        let stderr = stderr_of_failure(cx(&home).args(["olly", "skills", "create"]).args(args));
        assert!(stderr.contains("Usage"), "{args:?}: {stderr}");
    }
}

#[tokio::test]
async fn update_enable_and_disable_send_only_their_own_fields() {
    let (server, home) = server_with_profile().await;
    let file = content_file(&home, "new content");
    for (base, body) in [
        (PERSONAL, json!({"description": "New description"})),
        (TEAM, json!({"name": "New name", "content": "new content"})),
        (PERSONAL, json!({"enabled": true})),
        (TEAM, json!({"enabled": false})),
        (PERSONAL, json!({"manual": true})),
        (TEAM, json!({"manual": false})),
    ] {
        Mock::given(method("PUT"))
            .and(path(format!("{base}/{ID}")))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(skill_row(
                ID,
                "Checkout runbook",
                true,
            )))
            .expect(1)
            .mount(&server)
            .await;
    }

    for (args, said) in [
        (
            &["update", ID, "--description", "New description"][..],
            "Updated personal Olly skill",
        ),
        (
            &[
                "update",
                ID,
                "--name",
                "New name",
                "--content-file",
                &file,
                "--team",
            ],
            "Updated team Olly skill",
        ),
        (&["enable", ID], "Enabled personal Olly skill"),
        (&["disable", ID, "--team"], "Disabled team Olly skill"),
        (
            &["update", ID, "--manual", "true"],
            "Updated personal Olly skill",
        ),
        (
            &["update", ID, "--manual", "false", "--team"],
            "Updated team Olly skill",
        ),
    ] {
        let output = cx(&home)
            .args(["olly", "skills"])
            .args(args)
            .arg("--yes")
            .output()
            .expect("cx must run");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {stderr}");
        assert!(stderr.contains(said), "{args:?}: {stderr}");
    }
}

#[tokio::test]
async fn delete_accepts_the_null_body_the_api_returns() {
    let (server, home) = server_with_profile().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{TEAM}/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_string("null"))
        .expect(1)
        .mount(&server)
        .await;

    let output = cx(&home)
        .args(["olly", "skills", "delete", ID, "--team", "--yes"])
        .output()
        .expect("cx must run");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("Deleted team Olly skill {ID}")),
        "{stderr}"
    );
}

#[tokio::test]
async fn every_write_needs_confirmation_and_read_only_blocks_it() {
    let (_server, home) = no_request_server().await;
    let file = content_file(&home, "content");

    for args in [
        &[
            "create",
            "--name",
            "x",
            "--description",
            "d",
            "--content-file",
            &file,
        ][..],
        &["update", ID, "--name", "x"],
        &["enable", ID],
        &["disable", ID],
        &["delete", ID],
    ] {
        let stderr = stderr_of_failure(
            cx(&home)
                .env("CX_AGENT_MODE", "1")
                .args(["olly", "skills"])
                .args(args),
        );
        assert!(
            stderr.contains("requires user confirmation"),
            "{args:?}: {stderr}"
        );

        let stderr = stderr_of_failure(
            cx(&home)
                .args(["--read-only", "olly", "skills"])
                .args(args)
                .arg("--yes"),
        );
        assert!(stderr.contains("read-only"), "{args:?}: {stderr}");
    }
}

#[tokio::test]
async fn limits_and_bad_arguments_fail_before_any_request() {
    let (_server, home) = no_request_server().await;
    let file = content_file(&home, "content");
    let blank = home.join("blank.md");
    std::fs::write(&blank, " \n").unwrap();
    let long_name = "a".repeat(65);
    let long_description = "d".repeat(1_201);

    for (args, said) in [
        (
            &[
                "create",
                "--name",
                &long_name,
                "--description",
                "d",
                "--content-file",
                &file,
            ][..],
            "--name is too long: 65 characters. The limit is 64.",
        ),
        (
            &[
                "create",
                "--name",
                "run_book",
                "--description",
                "d",
                "--content-file",
                &file,
            ],
            "only letters",
        ),
        (
            &[
                "create",
                "--name",
                "x",
                "--description",
                &long_description,
                "--content-file",
                &file,
            ],
            "--description is too long: 1201 characters. The limit is 1200.",
        ),
        (
            &[
                "create",
                "--name",
                "x",
                "--description",
                "d",
                "--content-file",
                blank.to_str().unwrap(),
            ],
            "is blank",
        ),
        (
            &[
                "create",
                "--name",
                "x",
                "--description",
                "d",
                "--content-file",
                "/no/such/file.md",
            ],
            "Cannot read --content-file '/no/such/file.md'",
        ),
        (&["update", ID, "--name", "x-"], "hyphen"),
        // `update` with no field flag is refused by the argument parser.
        (&["update", ID], "--name"),
        (&["enable", "not-a-uuid"], "not a skill ID"),
    ] {
        let stderr = stderr_of_failure(cx(&home).args(["olly", "skills"]).args(args).arg("--yes"));
        assert!(stderr.contains(said), "{args:?}: {stderr}");
    }

    // Content over the limit, counted in characters.
    let long = home.join("long.md");
    std::fs::write(&long, "é".repeat(40_961)).unwrap();
    let stderr = stderr_of_failure(cx(&home).args([
        "olly",
        "skills",
        "update",
        ID,
        "--content-file",
        long.to_str().unwrap(),
        "--yes",
    ]));
    assert!(
        stderr.contains("too long: 40961 characters. The limit is 40960."),
        "{stderr}"
    );
}

#[tokio::test]
async fn conflicts_and_rejections_are_explained() {
    let (server, home) = server_with_profile().await;
    let file = content_file(&home, "content");
    let quota =
        "You can have at most 30 skills. Delete an existing skill before creating a new one.";
    let rejected = "The content was flagged as prompt injection.";
    // Each mock answers one request, in mount order.
    for (status, detail) in [
        (409, "Resource already exists"),
        (409, quota),
        (422, rejected),
    ] {
        Mock::given(method("POST"))
            .and(path(PERSONAL))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({"detail": detail})))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }
    let create = || {
        stderr_of_failure(cx(&home).args([
            "olly",
            "skills",
            "create",
            "--name",
            "x",
            "--description",
            "d",
            "--content-file",
            &file,
            "--yes",
        ]))
    };

    let generic = create();
    assert!(generic.contains("name already exists"), "{generic}");
    assert!(!generic.contains("limit"), "{generic}");
    let own_quota = create();
    assert!(own_quota.contains(quota), "{own_quota}");
    let flagged = create();
    assert!(
        flagged.contains("422") && flagged.contains(rejected),
        "{flagged}"
    );
}

#[tokio::test]
async fn not_found_points_at_the_other_scope() {
    let (server, home) = server_with_profile().await;
    let not_found =
        || ResponseTemplate::new(404).set_body_json(json!({"detail": "Resource not found"}));
    Mock::given(method("DELETE"))
        .and(path(format!("{PERSONAL}/{ID}")))
        .respond_with(not_found())
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{TEAM}/{ID}")))
        .respond_with(not_found())
        .expect(1)
        .mount(&server)
        .await;

    let personal = stderr_of_failure(cx(&home).args(["olly", "skills", "delete", ID, "--yes"]));
    assert!(
        personal.contains(&format!(
            "API request failed (404): No personal Olly skill has ID {ID}. \
             If it is a team skill, pass --team (check with `cx olly skills get {ID} --team`)."
        )),
        "{personal}"
    );
    let team =
        stderr_of_failure(cx(&home).args(["olly", "skills", "enable", ID, "--team", "--yes"]));
    assert!(
        team.contains(&format!(
            "API request failed (404): No team Olly skill has ID {ID}. \
             If it is a personal skill, leave out --team (check with `cx olly skills get {ID}`)."
        )),
        "{team}"
    );
}

#[tokio::test]
async fn forbidden_answers_explain_the_key_type_and_extension_skills() {
    let (server, home) = server_with_profile().await;
    let team_key =
        "A user identity is required. Team API keys are not supported for this endpoint.";
    Mock::given(method("GET"))
        .and(path(PERSONAL))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"detail": team_key})))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{TEAM}/{ID}")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"detail": "Access denied"})))
        .mount(&server)
        .await;

    let personal = stderr_of_failure(cx(&home).args(["olly", "skills", "list"]));
    assert!(
        personal.contains("Personal skills need a personal API key or a logged-in profile"),
        "{personal}"
    );
    assert!(personal.contains("--team"), "{personal}");

    let edit = stderr_of_failure(cx(&home).args([
        "olly", "skills", "update", ID, "--name", "x", "--team", "--yes",
    ]));
    assert!(edit.contains("Coralogix Extension"), "{edit}");
    let toggle =
        stderr_of_failure(cx(&home).args(["olly", "skills", "disable", ID, "--team", "--yes"]));
    assert!(!toggle.contains("Coralogix Extension"), "{toggle}");
}

#[tokio::test]
async fn other_uuid_spellings_are_sent_in_the_hyphenated_form() {
    let (server, home) = server_with_profile().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{PERSONAL}/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_string("null"))
        .expect(1)
        .mount(&server)
        .await;
    let output = cx(&home)
        .args(["olly", "skills", "delete", &ID.replace('-', ""), "--yes"])
        .output()
        .expect("cx must run");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn a_large_toon_list_spills_to_a_file_and_json_does_not() {
    let (server, home) = server_with_profile().await;
    let rows = json!([skill_row(ID, "Checkout runbook", true)]);
    Mock::given(method("GET"))
        .and(path(TEAM))
        .respond_with(ResponseTemplate::new(200).set_body_json(rows.clone()))
        .mount(&server)
        .await;
    let spill_dir = home.join("spill");
    std::fs::create_dir_all(&spill_dir).unwrap();
    std::fs::write(
        home.join(".cx").join("config.toml"),
        format!(
            "default_profile = \"default\"\nmax_dataprime_direct_output_size = 100\ntemp_dir = {:?}\n",
            spill_dir.to_str().unwrap()
        ),
    )
    .unwrap();

    let list = ["olly", "skills", "list", "--team", "--include-content"];
    let toon = stdout_of(cx(&home).args(list).args(["-o", "toon"]));
    assert!(toon.contains("1 team Olly skills are too large"), "{toon}");
    assert!(toon.contains("Written to:"), "{toon}");
    assert!(!toon.contains("Check the gateway"), "{toon}");
    let spilled = std::fs::read_dir(&spill_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let content: Value =
        serde_json::from_str(&std::fs::read_to_string(spilled.path()).unwrap()).unwrap();
    assert_eq!(content, rows);

    // JSON is piped to jq, so it stays on stdout whatever its size.
    let json_out = stdout_of(cx(&home).args(list).args(["-o", "json"]));
    assert_eq!(serde_json::from_str::<Value>(&json_out).unwrap(), rows);
    // The table has no content, so it is never spilled.
    let table = stdout_of(cx(&home).args(list));
    assert!(table.contains("Checkout runbook"), "{table}");
}
