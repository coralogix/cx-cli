//! `cx olly`: one paid, slow `ask` round-trip and one `ask --no-wait` +
//! `interactions get` (both skippable with `CX_E2E_SKIP_OLLY=1`), the artifact
//! commands, the read-only chat and model commands, the chat write lifecycle,
//! and the rules and skills lifecycles for team and personal scope.

use crate::harness;

fn skip_olly_ask(test_name: &str) -> bool {
    if std::env::var_os("CX_E2E_SKIP_OLLY").is_some() {
        eprintln!("[e2e] skipping {test_name}: CX_E2E_SKIP_OLLY is set");
        return true;
    }
    false
}

/// One short ask that drives every flag: a new chat with --model/--reasoning-effort/--timeout/
/// --agent-to-agent-mode in JSON mode, then a follow-up on the same chat
/// via --chat-id in text mode. Both prompts ask for a one-word reply to keep
/// the cost and the wall time down.
#[test]
#[ignore]
fn olly_ask_round_trip_with_all_flags() {
    if harness::require_creds("olly_ask_round_trip_with_all_flags").is_none()
        || skip_olly_ask("olly_ask_round_trip_with_all_flags")
    {
        return;
    }
    let args = [
        "olly",
        "ask",
        "Reply with the single word OK and nothing else.",
        "--model",
        "gpt-balanced",
        "--reasoning-effort",
        "low",
        "--timeout",
        "600",
        "--agent-to-agent-mode",
        "-o",
        "json",
    ];
    // Olly is a per-team entitlement. A team without it answers 403 before a
    // chat is created; that is the API's answer, not a CLI defect, and it
    // leaves nothing else to assert on.
    let first_try = harness::cx().args(args).output().expect("cx must run");
    if !first_try.status.success() {
        let stderr = String::from_utf8_lossy(&first_try.stderr);
        if stderr.contains("AI features are not enabled") {
            eprintln!(
                "[e2e] not covered: olly ask - AI features are not enabled for the test team \
                 (API answered: {})",
                stderr.trim()
            );
            return;
        }
        panic!("cx olly ask failed: {stderr}");
    }
    let v: serde_json::Value =
        serde_json::from_slice(&first_try.stdout).expect("olly ask -o json must print valid JSON");
    harness::assert_nonempty_array_of_objects_with_keys(
        &v,
        &["chat_id", "interaction_id", "status"],
    );
    let first = &v[0];
    let chat_id = first["chat_id"]
        .as_str()
        .expect("chat_id is a string")
        .to_string();
    assert!(!chat_id.is_empty());
    assert!(first["interaction_id"].is_string(), "{first}");
    assert!(
        first["response"]
            .as_str()
            .is_some_and(|r| !r.trim().is_empty()),
        "a completed ask carries the assistant text: {first}"
    );

    let text = harness::run_ok_nonempty(&[
        "olly",
        "ask",
        "Reply with the single word OK again.",
        "--chat-id",
        &chat_id,
        "--timeout",
        "600",
        "-o",
        "text",
    ]);
    let text = String::from_utf8_lossy(&text);
    assert!(
        text.contains("Chat ID:"),
        "text output names the chat: {text}"
    );
    assert!(
        text.contains(&chat_id),
        "--chat-id continues the same chat: {text}"
    );
}

/// Automations need a user identity. With a personal API key this lists
/// the user's tasks; with the team API key that CI uses, the CLI refuses before
/// any request (the API would answer 403) and says what to use instead. The write commands create a task that runs
/// a paid prompt and can notify people, so they are covered by wiremock only
/// (`tests/olly/automations.rs`).
#[test]
#[ignore]
fn olly_automations_list_or_team_key_refusal() {
    if harness::require_creds("olly_automations_list_or_team_key_refusal").is_none() {
        return;
    }
    let output = harness::run_raw(&["olly", "automations", "list", "-o", "json"]);
    if output.status.success() {
        let tasks = harness::parse_json(&output.stdout).expect("list -o json must print JSON");
        harness::assert_array_of_objects_with_keys(&tasks, &["id", "title", "trigger", "enabled"]);
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("team API key")
                && stderr.contains("Use a personal API key or a logged-in profile."),
            "unexpected failure: {}",
            harness::redact(&stderr)
        );
        eprintln!(
            "[e2e] not covered: olly automations list/get/runs - the test key is a team \
             API key, and automations need a user identity"
        );
    }
    eprintln!(
        "[e2e] not covered: olly automations create/update/set-schedule/enable/disable/\
         share/delete/run - a task runs a paid prompt and can notify people; wiremock only"
    );
}

/// Ask without waiting, then read the interaction back with the IDs it
/// printed. Does not wait for Olly to finish: any of the five statuses is a
/// valid answer here.
#[test]
#[ignore]
fn olly_ask_no_wait_then_interactions_get() {
    if harness::require_creds("olly_ask_no_wait_then_interactions_get").is_none()
        || skip_olly_ask("olly_ask_no_wait_then_interactions_get")
    {
        return;
    }
    let asked = harness::cx()
        .args([
            "olly",
            "ask",
            "Reply with the single word OK and nothing else.",
            "--no-wait",
            "--agent-to-agent-mode",
            "-o",
            "json",
        ])
        .output()
        .expect("cx must run");
    if !asked.status.success() {
        let stderr = String::from_utf8_lossy(&asked.stderr);
        if stderr.contains("AI features are not enabled") {
            eprintln!(
                "[e2e] not covered: olly ask --no-wait / interactions get - AI features are not \
                 enabled for the test team (API answered: {})",
                stderr.trim()
            );
            return;
        }
        panic!("cx olly ask --no-wait failed: {stderr}");
    }
    let keys = ["chat_id", "interaction_id", "status"];
    let v: serde_json::Value =
        serde_json::from_slice(&asked.stdout).expect("olly ask -o json must print valid JSON");
    harness::assert_nonempty_array_of_objects_with_keys(&v, &keys);
    let chat_id = v[0]["chat_id"].as_str().expect("chat_id is a string");
    let interaction_id = v[0]["interaction_id"]
        .as_str()
        .expect("interaction_id is a string");

    let got = harness::run_ok_nonempty(&[
        "olly",
        "interactions",
        "get",
        chat_id,
        interaction_id,
        "-o",
        "json",
    ]);
    let got: serde_json::Value =
        serde_json::from_slice(&got).expect("interactions get -o json must print valid JSON");
    harness::assert_nonempty_array_of_objects_with_keys(&got, &keys);
    assert_eq!(got[0]["chat_id"], v[0]["chat_id"]);
    assert_eq!(got[0]["interaction_id"], v[0]["interaction_id"]);
    let status = got[0]["status"].as_str().unwrap_or_default().to_lowercase();
    assert!(
        ["in_progress", "completed", "error", "stopped", "timed_out"].contains(&status.as_str()),
        "unexpected status: {got}"
    );
}

#[test]
#[ignore]
fn olly_artifacts_list() {
    if harness::require_creds("olly_artifacts_list").is_none() {
        return;
    }
    let v = harness::run_ok_json(&["olly", "artifacts", "list", "-o", "json"]);
    harness::assert_array_of_objects_with_keys(
        &v,
        &[
            "id",
            "type",
            "chat_id",
            "chat_title",
            "chat_type",
            "interaction_id",
            "created_at",
        ],
    );
    let text = harness::run_ok_nonempty(&["olly", "artifacts", "list"]);
    let text = String::from_utf8_lossy(&text);
    if v.as_array().unwrap().is_empty() {
        assert!(text.contains("No artifacts found"), "{text}");
    } else {
        assert!(text.contains("ID"), "{text}");
    }
    harness::run_ok(&["olly", "artifacts", "list", "-o", "toon"]);
}

/// A page of one, then every filter in one call built from that row: its
/// chat, its type and its own `created_at` as both time bounds. The row must
/// come back, which also proves the bounds are inclusive at full precision.
/// With two artifacts on the team, `--offset 1` must return the other one.
#[test]
#[ignore]
fn olly_artifacts_list_filters_and_pagination() {
    if harness::require_creds("olly_artifacts_list_filters_and_pagination").is_none() {
        return;
    }
    let page = harness::run_ok_json(&["olly", "artifacts", "list", "--limit", "1", "-o", "json"]);
    let page = harness::assert_array(&page);
    assert!(page.len() <= 1, "--limit 1 returned {} rows", page.len());

    let Some(first) = page.first() else {
        eprintln!("[e2e] olly artifacts list filters: no artifacts on test team");
        return;
    };
    let id = first["id"].as_str().expect("id");
    let chat_id = first["chat_id"].as_str().expect("chat_id");
    let artifact_type = first["type"].as_str().expect("type");
    let created_at = first["created_at"].as_str().expect("created_at");
    let filtered = harness::run_ok_json(&[
        "olly",
        "artifacts",
        "list",
        "--chat-id",
        chat_id,
        "--type",
        artifact_type,
        "--start",
        created_at,
        "--end",
        created_at,
        "--limit",
        "5",
        "--offset",
        "0",
        "-o",
        "json",
    ]);
    let filtered = harness::assert_array(&filtered);
    assert!(filtered.len() <= 5, "--limit 5 returned {}", filtered.len());
    assert!(
        filtered.iter().any(|row| row["id"] == id),
        "artifact {id} missing from its own chat, type and time window"
    );
    for row in filtered {
        assert_eq!(row["chat_id"], chat_id);
        assert_eq!(row["type"], artifact_type);
        assert_eq!(row["created_at"], created_at);
    }

    let second = harness::run_ok_json(&[
        "olly",
        "artifacts",
        "list",
        "--limit",
        "1",
        "--offset",
        "1",
        "-o",
        "json",
    ]);
    match harness::assert_array(&second).first() {
        Some(row) => assert_ne!(row["id"], id, "--offset 1 returned the first row again"),
        None => eprintln!("[e2e] olly artifacts list offset: only one artifact on test team"),
    }
}

/// `get` on a real artifact when the team has one; a made-up id is a 404
/// either way.
#[test]
#[ignore]
fn olly_artifacts_get() {
    if harness::require_creds("olly_artifacts_get").is_none() {
        return;
    }
    let list = harness::run_ok_json(&["olly", "artifacts", "list", "-o", "json"]);
    match list.as_array().and_then(|a| a.first()) {
        Some(first) => {
            let id = first["id"].as_str().expect("artifact id").to_string();
            let v = harness::run_ok_json(&["olly", "artifacts", "get", &id, "-o", "json"]);
            harness::assert_nonempty_array_of_objects_with_keys(&v, &["id", "filename"]);
            assert_eq!(v[0]["id"], id);
            harness::run_ok_nonempty(&["olly", "artifacts", "get", &id]);
        }
        None => {
            eprintln!("[e2e] olly artifacts get: no artifacts on test team, only the 404 path runs")
        }
    }

    let output = harness::cx()
        .args([
            "olly",
            "artifacts",
            "get",
            "00000000-0000-0000-0000-000000000000",
            "-o",
            "json",
        ])
        .output()
        .expect("cx must run");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("404"), "{stderr}");
}

#[test]
#[ignore]
fn olly_models() {
    if harness::require_creds("olly_models").is_none() {
        return;
    }
    let v = harness::run_ok_json(&["olly", "models", "-o", "json"]);
    harness::assert_nonempty_array_of_objects_with_keys(
        &v,
        &["name", "display_name", "served_model", "reasoning_efforts"],
    );
    let text = harness::run_ok_nonempty(&["olly", "models"]);
    let text = String::from_utf8_lossy(&text);
    for alias in v.as_array().unwrap() {
        assert!(text.contains(alias["name"].as_str().unwrap()), "{text}");
    }
    harness::run_ok(&["olly", "models", "-o", "toon"]);
}

/// `list` with paging and a type filter; `get` on a made-up id is a 404.
#[test]
#[ignore]
fn olly_chats_list_and_get() {
    if harness::require_creds("olly_chats_list_and_get").is_none() {
        return;
    }
    let v = harness::run_ok_json(&["olly", "chats", "list", "--limit", "2", "-o", "json"]);
    harness::assert_array_of_objects_with_keys(&v, &["id", "title", "type", "created_at"]);
    let chats = v.as_array().unwrap();
    assert!(chats.len() <= 2, "--limit 2 returned {}", chats.len());

    let text = harness::run_ok_nonempty(&["olly", "chats", "list", "--limit", "2"]);
    let text = String::from_utf8_lossy(&text);
    // Other tests create chats in parallel, so this call may see a chat the
    // JSON call did not.
    assert!(
        text.contains("TITLE") || text.contains("No chats found"),
        "{text}"
    );
    harness::run_ok(&["olly", "chats", "list", "--limit", "2", "-o", "toon"]);

    let typed = harness::run_ok_json(&[
        "olly",
        "chats",
        "list",
        "--type",
        "ai_connector",
        "--limit",
        "5",
        "--offset",
        "1",
        "-o",
        "json",
    ]);
    for chat in harness::assert_array(&typed) {
        assert_eq!(chat["type"], "ai_connector", "{chat}");
    }

    // `get` on a real chat is in `olly_chats_write_lifecycle`: a chat listed
    // here may be one that test is deleting.
    let stderr = harness::run_fail(&[
        "olly",
        "chats",
        "get",
        "00000000-0000-0000-0000-000000000000",
    ]);
    assert!(stderr.contains("404"), "{stderr}");
}

/// rename -> share -> stop -> delete on a chat this test creates. The CLI has
/// no command that creates an empty chat (`ask` does, but it is paid and
/// slow), so the chat comes from the API client directly.
#[test]
#[ignore]
fn olly_chats_write_lifecycle() {
    if harness::require_write_creds("olly_chats_write_lifecycle").is_none() {
        return;
    }
    let api = coralogix_cli::commands::olly::api::OllyApi::from_client(harness::api_client());
    let chat_id = match harness::block_on(api.create_chat()) {
        Ok(chat) => chat.id,
        // Olly is a per-team entitlement: without it, creating a chat is a 403.
        Err(e) if e.to_string().contains("AI features are not enabled") => {
            eprintln!(
                "[e2e] not covered: olly chats rename/share/stop/delete - AI features are \
                 not enabled for the test team (API answered: {e})"
            );
            return;
        }
        Err(e) => panic!("creating a chat failed: {e}"),
    };
    let mut cleanup = harness::Cleanup::new(&["olly", "chats", "delete", &chat_id]);

    let title = harness::unique_name("olly-chat");
    harness::run_write_ok(&["olly", "chats", "rename", &chat_id, &title]);
    let chat = harness::run_ok_json(&["olly", "chats", "get", &chat_id, "-o", "json"]);
    harness::assert_object_with_keys(&chat, &["id", "messages", "interactions"]);
    assert_eq!(chat["title"], title, "{chat}");
    let text = harness::run_ok_nonempty(&["olly", "chats", "get", &chat_id]);
    assert!(String::from_utf8_lossy(&text).contains(&chat_id));

    harness::run_write_ok(&["olly", "chats", "share", &chat_id, "--with", "org"]);
    let chat = harness::run_ok_json(&["olly", "chats", "get", &chat_id, "-o", "json"]);
    assert_eq!(
        chat["shared_options"]["shared_type"], "entire_organization",
        "{chat}"
    );
    let entity = harness::unique_name("olly-entity");
    harness::run_write_ok(&[
        "olly",
        "chats",
        "share",
        &chat_id,
        "--with",
        "entities",
        "--entity-id",
        &entity,
    ]);
    let chat = harness::run_ok_json(&["olly", "chats", "get", &chat_id, "-o", "json"]);
    assert_eq!(
        chat["shared_options"]["shared_type"], "specific_entities",
        "{chat}"
    );
    assert_eq!(
        chat["shared_options"]["shared_entity_ids"][0], entity,
        "{chat}"
    );

    harness::run_write_ok(&["olly", "chats", "share", &chat_id, "--with", "private"]);
    let chat = harness::run_ok_json(&["olly", "chats", "get", &chat_id, "-o", "json"]);
    assert_eq!(chat["shared_options"]["shared_type"], "private", "{chat}");

    // `stop` on an answer that has already finished: the API answers 400.
    // An unknown interaction ID is a 404, the same as a wrong path, so the
    // test asks one short question to get a real, finished interaction.
    if !skip_olly_ask("olly_chats_write_lifecycle stop step") {
        let asked = harness::run_ok_json(&[
            "olly",
            "ask",
            "Reply with the single word OK and nothing else.",
            "--chat-id",
            &chat_id,
            "--timeout",
            "600",
            "-o",
            "json",
        ]);
        let interaction_id = asked[0]["interaction_id"]
            .as_str()
            .unwrap_or_else(|| panic!("olly ask -o json names the interaction: {asked}"))
            .to_string();
        let stderr = harness::run_fail(&["olly", "chats", "stop", &chat_id, &interaction_id]);
        assert!(stderr.contains("(400)"), "{stderr}");
    }

    harness::run_write_ok(&["olly", "chats", "delete", &chat_id]);
    cleanup.disarm();
    let stderr = harness::run_fail(&["olly", "chats", "get", &chat_id]);
    assert!(stderr.contains("404"), "{stderr}");
}

/// list -> create -> get -> update -> disable -> enable -> delete, then `get`
/// must fail. `scope` is `&["--team"]` for team rules and empty for personal
/// ones.
fn rules_lifecycle(scope: &[&str]) {
    let label = if scope.is_empty() { "personal" } else { "team" };
    let with_scope = |args: &[&str]| -> Vec<String> {
        let mut full = vec!["olly".to_string(), "rules".to_string()];
        full.extend(args.iter().chain(scope).map(|s| s.to_string()));
        full
    };
    let run_json = |args: &[&str], write: bool| -> serde_json::Value {
        let mut full = with_scope(args);
        full.extend(["-o".to_string(), "json".to_string()]);
        let full: Vec<&str> = full.iter().map(String::as_str).collect();
        if write {
            harness::run_write_json(&full)
        } else {
            harness::run_ok_json(&full)
        }
    };

    // Reads need no write permission, so check the list shape first: it is
    // covered even when `create` is refused below. A team API key cannot
    // read personal rules at all.
    let listed = harness::cx()
        .args(with_scope(&["list", "-o", "json"]))
        .output()
        .expect("cx must run");
    let team_key = |stderr: &str| stderr.contains("user identity is required");
    if listed.status.success() {
        let v: serde_json::Value =
            serde_json::from_slice(&listed.stdout).expect("olly rules list -o json");
        harness::assert_array_of_objects_with_keys(&v, &["id", "rule", "enabled", "created_at"]);
    } else {
        let stderr = String::from_utf8_lossy(&listed.stderr);
        if team_key(&stderr) || stderr.contains("AI features are not enabled") {
            eprintln!(
                "[e2e] not covered: olly rules ({label}) - {}",
                harness::redact(stderr.trim())
            );
            return;
        }
        panic!("cx olly rules list ({label}) failed: {stderr}");
    }

    // The test key may lack olly-team-rules:Manage, which is a 403 on every
    // team write. Personal writes check no permission, so there a 403 fails.
    // The words after the unique name make the text read as an instruction
    // to the content check; the name still leads, so the sweeper finds it.
    let text = format!("{} answer briefly", harness::unique_name("olly-rule"));
    let mut create = with_scope(&["create", "--rule", &text]);
    create.extend(["--yes", "-o", "json"].map(String::from));
    let created = harness::cx().args(&create).output().expect("cx must run");
    if !created.status.success() {
        let stderr = String::from_utf8_lossy(&created.stderr);
        if stderr.contains("AI features are not enabled")
            || (!scope.is_empty() && stderr.contains("Permission denied"))
        {
            eprintln!(
                "[e2e] not covered: olly rules ({label}) create/update/enable/disable/delete - \
                 the API answered 403 for the test key ({})",
                harness::redact(stderr.trim())
            );
            return;
        }
        panic!("cx olly rules create ({label}) failed: {stderr}");
    }
    let rule: serde_json::Value = serde_json::from_slice(&created.stdout)
        .expect("olly rules create -o json must print valid JSON");
    harness::assert_object_with_keys(&rule, &["id", "rule", "enabled", "created_at"]);
    assert_eq!(rule["rule"], text, "{rule}");
    let id = rule["id"].as_str().expect("rule id").to_string();
    let delete = with_scope(&["delete", &id]);
    let delete: Vec<&str> = delete.iter().map(String::as_str).collect();
    let mut cleanup = harness::Cleanup::new(&delete);

    let list = run_json(&["list"], false);
    harness::assert_nonempty_array_of_objects_with_keys(
        &list,
        &["id", "rule", "enabled", "created_at"],
    );
    assert!(
        harness::assert_array(&list).iter().any(|r| r["id"] == id),
        "the new rule is listed: {list}"
    );
    for format in ["text", "toon"] {
        let mut args = with_scope(&["list"]);
        args.extend(["-o".to_string(), format.to_string()]);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = harness::run_ok_nonempty(&args);
        assert!(String::from_utf8_lossy(&out).contains(&id), "{format} list");
    }

    let got = run_json(&["get", &id], false);
    assert_eq!(got["rule"], text, "{got}");
    let get_text = with_scope(&["get", &id]);
    let get_text: Vec<&str> = get_text.iter().map(String::as_str).collect();
    let out = harness::run_ok_nonempty(&get_text);
    assert!(String::from_utf8_lossy(&out).contains(&text));

    let new_text = format!("{} answer in detail", harness::unique_name("olly-rule"));
    let updated = run_json(&["update", &id, "--rule", &new_text], true);
    assert_eq!(updated["rule"], new_text, "{updated}");
    assert_eq!(updated["id"], id, "{updated}");

    let disabled = run_json(&["disable", &id], true);
    assert_eq!(disabled["enabled"], false, "{disabled}");
    assert_eq!(disabled["rule"], new_text, "disable keeps the text");
    // A disabled team rule is visible only with olly-team-rules:Manage. The
    // key that created it has that permission, so `get` should still work.
    let raw = harness::run_raw(&get_text);
    if !raw.status.success() {
        eprintln!(
            "[e2e] note: `olly rules get` ({label}) does not see a disabled rule with this \
             key; see \"To verify during implementation\" in HEA-87"
        );
    }

    let enabled = run_json(&["enable", &id], true);
    assert_eq!(enabled["enabled"], true, "{enabled}");

    harness::run_write_ok(&delete);
    cleanup.disarm();
    let stderr = harness::run_fail(&get_text);
    assert!(stderr.contains("404"), "{stderr}");
}

#[test]
#[ignore]
fn olly_team_rules_lifecycle() {
    if harness::require_write_creds("olly_team_rules_lifecycle").is_none() {
        return;
    }
    rules_lifecycle(&["--team"]);
}

#[test]
#[ignore]
fn olly_personal_rules_lifecycle() {
    if harness::require_write_creds("olly_personal_rules_lifecycle").is_none() {
        return;
    }
    rules_lifecycle(&[]);
}

/// Reads only: a rule on the shared test team would change what its users can
/// use. The key may lack `team-ai-settings:Manage`, which is a 403.
#[test]
#[ignore]
fn olly_model_restrictions_list() {
    if harness::require_creds("olly_model_restrictions_list").is_none() {
        return;
    }
    let output = harness::cx()
        .args(["olly", "model-restrictions", "list", "-o", "json"])
        .output()
        .expect("cx must run");
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("team-ai-settings:Manage"),
            "cx olly model-restrictions list failed: {stderr}"
        );
        eprintln!(
            "[e2e] not covered: olly model-restrictions list - {}",
            harness::redact(stderr.trim())
        );
        return;
    }
    let v: serde_json::Value = serde_json::from_slice(&output.stdout)
        .expect("olly model-restrictions list -o json must print valid JSON");
    harness::assert_array_of_objects_with_keys(&v["users"], &["user_id", "email", "rule"]);
    harness::assert_array_of_objects_with_keys(&v["groups"], &["group_id", "group_name", "rule"]);
}

const SKILL_KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "content",
    "enabled",
    "created_at",
    "scope",
];

/// list -> create -> list -> get -> update -> disable -> enable -> delete, then
/// the skill must be gone from the list and from `get`. `scope` is `&["--team"]` for team skills
/// and empty for personal ones.
fn skills_lifecycle(scope: &[&str]) {
    let label = if scope.is_empty() { "personal" } else { "team" };
    let with_scope = |args: &[&str]| -> Vec<String> {
        let mut full = vec!["olly".to_string(), "skills".to_string()];
        full.extend(args.iter().chain(scope).map(|s| s.to_string()));
        full
    };
    let run_json = |args: &[&str], write: bool| -> serde_json::Value {
        let mut full = with_scope(args);
        full.extend(["-o".to_string(), "json".to_string()]);
        let full: Vec<&str> = full.iter().map(String::as_str).collect();
        if write {
            harness::run_write_json(&full)
        } else {
            harness::run_ok_json(&full)
        }
    };

    // Reads need no write permission, so check the list shape first: it is
    // covered even when `create` is refused below. A team API key cannot
    // read personal skills at all.
    let listed = harness::cx()
        .args(with_scope(&["list", "--include-content", "-o", "json"]))
        .output()
        .expect("cx must run");
    if listed.status.success() {
        let v: serde_json::Value =
            serde_json::from_slice(&listed.stdout).expect("olly skills list -o json");
        harness::assert_array_of_objects_with_keys(&v, SKILL_KEYS);
    } else {
        let stderr = String::from_utf8_lossy(&listed.stderr);
        if stderr.contains("user identity is required")
            || stderr.contains("AI features are not enabled")
        {
            eprintln!(
                "[e2e] not covered: olly skills ({label}) - {}",
                harness::redact(stderr.trim())
            );
            return;
        }
        panic!("cx olly skills list ({label}) failed: {stderr}");
    }

    // The test key may lack olly-team-skills:Manage, which is a 403 on every
    // team write. Personal writes check no permission, so there a 403 fails.
    let name = harness::unique_name("olly-skill");
    let content = "# cx e2e skill\n\nWhen asked about the cx e2e test, answer briefly.\n";
    // Removed when the test ends, also when an assertion fails.
    struct RemoveOnDrop(std::path::PathBuf);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let content_file = RemoveOnDrop(std::env::temp_dir().join(format!("{name}.md")));
    std::fs::write(&content_file.0, content).expect("write the skill content file");
    let file = content_file.0.to_string_lossy().into_owned();
    let mut create = with_scope(&[
        "create",
        "--name",
        &name,
        "--description",
        "Created by the cx e2e suite",
        "--content-file",
        &file,
    ]);
    create.extend(["--yes", "-o", "json"].map(String::from));
    let created = harness::cx().args(&create).output().expect("cx must run");
    if !created.status.success() {
        let stderr = String::from_utf8_lossy(&created.stderr);
        if stderr.contains("AI features are not enabled")
            || (!scope.is_empty() && stderr.contains("Permission denied"))
        {
            eprintln!(
                "[e2e] not covered: olly skills ({label}) create/update/enable/disable/delete - \
                 the API answered 403 for the test key ({})",
                harness::redact(stderr.trim())
            );
            return;
        }
        panic!("cx olly skills create ({label}) failed: {stderr}");
    }
    let skill: serde_json::Value = serde_json::from_slice(&created.stdout)
        .expect("olly skills create -o json must print valid JSON");
    harness::assert_object_with_keys(&skill, SKILL_KEYS);
    assert_eq!(skill["name"], name, "{skill}");
    assert_eq!(skill["content"], content, "the file is uploaded unchanged");
    assert_eq!(skill["scope"], label, "{skill}");
    let id = skill["id"].as_str().expect("skill id").to_string();
    let delete = with_scope(&["delete", &id]);
    let delete: Vec<&str> = delete.iter().map(String::as_str).collect();
    let mut cleanup = harness::Cleanup::new(&delete);

    let list = run_json(&["list"], false);
    assert!(
        harness::assert_array(&list)
            .iter()
            .any(|s| s["id"] == id && s.get("content").is_none()),
        "the new skill is listed without its content: {list}"
    );
    for format in ["text", "toon"] {
        let mut args = with_scope(&["list"]);
        args.extend(["-o".to_string(), format.to_string()]);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = harness::run_ok_nonempty(&args);
        assert!(String::from_utf8_lossy(&out).contains(&id), "{format} list");
    }

    let got = run_json(&["get", &id], false);
    assert_eq!(got["name"], name, "{got}");
    assert_eq!(got["content"], content, "{got}");

    // The same name again is the generic 409, which the CLI explains.
    let mut again = with_scope(&[
        "create",
        "--name",
        &name,
        "--description",
        "d",
        "--content-file",
        &file,
    ]);
    again.push("--yes".to_string());
    let again: Vec<&str> = again.iter().map(String::as_str).collect();
    let stderr = harness::run_fail(&again);
    assert!(stderr.contains("name already exists"), "{stderr}");

    let updated = run_json(
        &[
            "update",
            &id,
            "--description",
            "Updated by the cx e2e suite",
        ],
        true,
    );
    assert_eq!(updated["description"], "Updated by the cx e2e suite");
    assert_eq!(updated["name"], name, "update keeps the other fields");
    assert_eq!(updated["content"], content, "update keeps the other fields");

    let disabled = run_json(&["disable", &id], true);
    assert_eq!(disabled["enabled"], false, "{disabled}");
    let enabled = run_json(&["enable", &id], true);
    assert_eq!(enabled["enabled"], true, "{enabled}");
    let manual = run_json(&["update", &id, "--manual", "true"], true);
    assert_eq!(manual["manual"], true, "{manual}");

    std::fs::write(
        &content_file.0,
        "---\ndescription: From a skill file\n---\n\n# New body\n",
    )
    .expect("write the skill file");
    let from_file = run_json(&["update", &id, "--skill-file", &file], true);
    assert_eq!(from_file["name"], name, "{from_file}");
    assert_eq!(from_file["description"], "From a skill file", "{from_file}");
    assert_eq!(from_file["content"], "# New body\n", "{from_file}");

    harness::run_write_ok(&delete);
    cleanup.disarm();
    let list = run_json(&["list"], false);
    assert!(
        !harness::assert_array(&list).iter().any(|s| s["id"] == id),
        "the deleted skill is gone: {list}"
    );
    let get = with_scope(&["get", &id]);
    let get: Vec<&str> = get.iter().map(String::as_str).collect();
    let stderr = harness::run_fail(&get);
    assert!(stderr.contains("Olly skill has ID"), "{stderr}");
}

#[test]
#[ignore]
fn olly_team_skills_lifecycle() {
    if harness::require_write_creds("olly_team_skills_lifecycle").is_none() {
        return;
    }
    skills_lifecycle(&["--team"]);
}

#[test]
#[ignore]
fn olly_personal_skills_lifecycle() {
    if harness::require_write_creds("olly_personal_skills_lifecycle").is_none() {
        return;
    }
    skills_lifecycle(&[]);
}
