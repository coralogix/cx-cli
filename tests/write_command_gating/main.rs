use assert_cmd::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_home() -> std::path::PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("cx_wgate_test_{}_{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cx_agent(args: &[&str]) -> (bool, String) {
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", temp_home());
    cmd.env("CX_AGENT_MODE", "1");
    cmd.env("CX_EXPERIMENTAL", "agent-context");
    cmd.env_remove("CLAUDECODE");
    cmd.env_remove("CLAUDE_CODE");
    cmd.args(["--api-key", "fake", "--region", "us1"]);
    cmd.args(args);
    let output = cmd.output().expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (!output.status.success(), stderr)
}

fn assert_gated(args: &[&str], label: &str) {
    let (failed, stderr) = cx_agent(args);
    assert!(
        failed && stderr.contains("requires user confirmation"),
        "{label}: expected confirmation gate, stderr: {stderr}"
    );
}

#[test]
fn iam_api_keys_delete() {
    assert_gated(
        &["iam", "api-keys", "delete", "nonexistent"],
        "iam api-keys delete",
    );
}

#[test]
fn iam_roles_delete() {
    assert_gated(
        &["iam", "roles", "delete", "nonexistent"],
        "iam roles delete",
    );
}

#[test]
fn iam_scopes_delete() {
    assert_gated(
        &["iam", "scopes", "delete", "nonexistent"],
        "iam scopes delete",
    );
}

#[test]
fn iam_users_set_status() {
    assert_gated(
        &[
            "iam",
            "users",
            "set-status",
            "--user-ids",
            "nonexistent",
            "--status",
            "active",
        ],
        "iam users set-status",
    );
}

#[test]
fn iam_team_groups_delete() {
    assert_gated(
        &["iam", "groups", "delete", "nonexistent"],
        "iam groups delete",
    );
}

#[test]
fn iam_ip_access_delete() {
    assert_gated(&["iam", "ip-access", "delete"], "iam ip-access delete");
}

#[test]
fn archive_metrics_enable() {
    assert_gated(&["archive", "metrics", "enable"], "archive metrics enable");
}

#[test]
fn archive_logs_set() {
    assert_gated(
        &["archive", "logs", "set", "--from-file", "/dev/null"],
        "archive logs set",
    );
}

#[test]
fn dashboards_create() {
    assert_gated(
        &["dashboards", "create", "--from-file", "/dev/null"],
        "dashboards create",
    );
}

#[test]
fn alerts_create() {
    assert_gated(
        &["alerts", "create", "--from-file", "/dev/null"],
        "alerts create",
    );
}

#[test]
fn alerts_suppression_rules_delete() {
    assert_gated(
        &["alerts", "suppression-rules", "delete", "nonexistent"],
        "alerts suppression-rules delete",
    );
}

#[test]
fn notifications_connectors_delete() {
    assert_gated(
        &["notifications", "connectors", "delete", "nonexistent"],
        "notifications connectors delete",
    );
}

#[test]
fn notifications_routers_delete() {
    assert_gated(
        &["notifications", "routers", "delete", "nonexistent"],
        "notifications routers delete",
    );
}

#[test]
fn notifications_presets_delete() {
    assert_gated(
        &["notifications", "presets", "delete", "nonexistent"],
        "notifications presets delete",
    );
}

#[test]
fn tco_delete() {
    assert_gated(&["tco", "delete", "nonexistent"], "tco delete");
}

#[test]
fn retentions_update() {
    assert_gated(
        &["retentions", "update", "--from-file", "/dev/null"],
        "retentions update",
    );
}

#[test]
fn e2m_delete() {
    assert_gated(&["e2m", "delete", "nonexistent"], "e2m delete");
}

#[test]
fn recording_rules_delete() {
    assert_gated(
        &["recording-rules", "delete", "nonexistent"],
        "recording-rules delete",
    );
}

#[test]
fn parsing_rules_delete() {
    assert_gated(
        &["parsing-rules", "delete", "nonexistent"],
        "parsing-rules delete",
    );
}

#[test]
fn infra_health_rules_create() {
    assert_gated(
        &[
            "infra",
            "health-rules",
            "create",
            "--from-file",
            "/dev/null",
        ],
        "infra health-rules create",
    );
}

#[test]
fn infra_health_rules_update() {
    assert_gated(
        &[
            "infra",
            "health-rules",
            "update",
            "rule-id",
            "--update-mask",
            "name",
            "--from-file",
            "/dev/null",
        ],
        "infra health-rules update",
    );
}

#[test]
fn infra_health_rules_delete() {
    assert_gated(
        &["infra", "health-rules", "delete", "rule-id"],
        "infra health-rules delete",
    );
}

#[test]
fn infra_health_rules_enable() {
    assert_gated(
        &["infra", "health-rules", "enable", "rule-id"],
        "infra health-rules enable",
    );
}

#[test]
fn infra_health_rules_disable() {
    assert_gated(
        &["infra", "health-rules", "disable", "rule-id"],
        "infra health-rules disable",
    );
}

#[test]
fn configuration_groups_create() {
    assert_gated(
        &["configuration-groups", "create", "--from-file", "/dev/null"],
        "configuration-groups create",
    );
}

#[test]
fn configuration_groups_update() {
    assert_gated(
        &[
            "configuration-groups",
            "update",
            "group-id",
            "--update-mask",
            "description",
            "--from-file",
            "/dev/null",
        ],
        "configuration-groups update",
    );
}

#[test]
fn configuration_groups_archive() {
    assert_gated(
        &["configuration-groups", "archive", "group-id"],
        "configuration-groups archive",
    );
}

#[test]
fn configuration_overlays_create() {
    assert_gated(
        &[
            "configuration-overlays",
            "create",
            "--from-file",
            "/dev/null",
        ],
        "configuration-overlays create",
    );
}

#[test]
fn configuration_overlays_update() {
    assert_gated(
        &[
            "configuration-overlays",
            "update",
            "overlay-id",
            "--update-mask",
            "description",
            "--from-file",
            "/dev/null",
        ],
        "configuration-overlays update",
    );
}

#[test]
fn configuration_overlays_archive() {
    assert_gated(
        &["configuration-overlays", "archive", "overlay-id"],
        "configuration-overlays archive",
    );
}

#[test]
fn enrichments_add() {
    assert_gated(
        &["enrichments", "add", "--from-file", "/dev/null"],
        "enrichments add",
    );
}

#[test]
fn enrichments_custom_delete() {
    assert_gated(
        &["enrichments", "custom", "delete", "nonexistent"],
        "enrichments custom delete",
    );
}

#[test]
fn integrations_delete() {
    assert_gated(
        &["integrations", "delete", "nonexistent"],
        "integrations delete",
    );
}

#[test]
fn integrations_extensions_deploy() {
    assert_gated(
        &[
            "integrations",
            "extensions",
            "deploy",
            "--from-file",
            "/dev/null",
        ],
        "integrations extensions deploy",
    );
}

#[test]
fn integrations_contextual_data_delete() {
    assert_gated(
        &["integrations", "contextual-data", "delete", "nonexistent"],
        "integrations contextual-data delete",
    );
}

#[test]
fn webhooks_delete() {
    assert_gated(&["webhooks", "delete", "nonexistent"], "webhooks delete");
}

#[test]
fn webhooks_actions_delete() {
    assert_gated(
        &["webhooks", "actions", "delete", "nonexistent"],
        "webhooks actions delete",
    );
}

#[test]
fn views_delete() {
    assert_gated(&["views", "delete", "nonexistent"], "views delete");
}

#[test]
fn views_folders_delete() {
    assert_gated(
        &["views", "folders", "delete", "nonexistent"],
        "views folders delete",
    );
}

#[test]
fn slos_delete() {
    assert_gated(&["slos", "delete", "nonexistent"], "slos delete");
}

#[test]
fn context_writes() {
    let writes: [&[&str]; 4] = [
        &[
            "memories",
            "create",
            "--title",
            "T",
            "--summary",
            "S",
            "--team-wide",
            "--body-file",
            "-",
        ],
        &[
            "instructions",
            "update",
            "x",
            "--expected-revision",
            "1",
            "--title",
            "T",
        ],
        &["memories", "delete", "x", "--expected-revision", "1"],
        &[
            "instructions",
            "revert",
            "x",
            "--to-revision",
            "1",
            "--expected-revision",
            "2",
        ],
    ];
    for args in writes {
        let full: Vec<&str> = ["context"].iter().chain(args).copied().collect();
        assert_gated(&full, &full.join(" "));
    }
}

#[test]
fn service_catalog_insight_types_archive() {
    assert_gated(
        &[
            "service-catalog",
            "insight-types",
            "archive",
            "--type",
            "no-slo",
        ],
        "service-catalog insight-types archive",
    );
}

#[test]
fn service_catalog_insight_types_archive_rejects_a_typo_before_confirming() {
    let (failed, stderr) = cx_agent(&[
        "service-catalog",
        "insight-types",
        "archive",
        "--type",
        "no-such-type",
    ]);
    assert!(
        failed
            && stderr.contains("unknown --type")
            && !stderr.contains("requires user confirmation"),
        "expected the type check before the confirmation gate, stderr: {stderr}"
    );
}

#[test]
fn service_catalog_insight_types_unarchive() {
    assert_gated(
        &[
            "service-catalog",
            "insight-types",
            "unarchive",
            "--type",
            "no-slo",
        ],
        "service-catalog insight-types unarchive",
    );
}

#[test]
fn product_analytics_saved_writes() {
    for kind in ["funnels", "pathways", "heatmaps"] {
        assert_gated(
            &["product-analytics", kind, "delete", "1"],
            &format!("product-analytics {kind} delete"),
        );
        assert_gated(
            &[
                "product-analytics",
                kind,
                "create",
                "--from-file",
                "missing.json",
            ],
            &format!("product-analytics {kind} create"),
        );
        assert_gated(
            &[
                "product-analytics",
                kind,
                "update",
                "1",
                "--from-file",
                "missing.json",
            ],
            &format!("product-analytics {kind} update"),
        );
    }
}

#[test]
fn product_analytics_settings_update() {
    assert_gated(
        &[
            "product-analytics",
            "settings",
            "update",
            "--enabled",
            "false",
        ],
        "product-analytics settings update",
    );
}

#[test]
fn olly_scheduled_tasks_writes() {
    let tasks = |args: &[&str]| {
        let mut all = vec!["olly", "scheduled-tasks"];
        all.extend_from_slice(args);
        assert_gated(&all, &all.join(" "));
    };
    tasks(&[
        "create",
        "--title",
        "T",
        "--prompt",
        "P",
        "--model",
        "gpt-5.2",
        "--start-at",
        "now+1h",
    ]);
    tasks(&["update", "nonexistent", "--title", "New title"]);
    tasks(&["set-schedule", "nonexistent", "--start-at", "now+1h"]);
    tasks(&["enable", "nonexistent"]);
    tasks(&["disable", "nonexistent"]);
    tasks(&["share", "nonexistent", "--with", "org"]);
    tasks(&["delete", "nonexistent"]);
    tasks(&["run", "nonexistent"]);
}

#[test]
fn olly_chats_rename() {
    assert_gated(
        &[
            "olly",
            "chats",
            "rename",
            "00000000-0000-0000-0000-000000000000",
            "New title",
        ],
        "olly chats rename",
    );
}

#[test]
fn olly_chats_delete() {
    assert_gated(
        &[
            "olly",
            "chats",
            "delete",
            "00000000-0000-0000-0000-000000000000",
        ],
        "olly chats delete",
    );
}

#[test]
fn olly_chats_share() {
    assert_gated(
        &[
            "olly",
            "chats",
            "share",
            "00000000-0000-0000-0000-000000000000",
            "--with",
            "org",
        ],
        "olly chats share",
    );
}

#[test]
fn olly_rules_writes() {
    for args in [
        &["olly", "rules", "create", "--rule", "x"][..],
        &[
            "olly",
            "rules",
            "update",
            "11111111-1111-4111-8111-111111111111",
            "--rule",
            "x",
        ],
        &[
            "olly",
            "rules",
            "enable",
            "11111111-1111-4111-8111-111111111111",
        ],
        &[
            "olly",
            "rules",
            "disable",
            "11111111-1111-4111-8111-111111111111",
            "--team",
        ],
        &[
            "olly",
            "rules",
            "delete",
            "11111111-1111-4111-8111-111111111111",
            "--team",
        ],
    ] {
        assert_gated(args, &args.join(" "));
    }
}

#[test]
fn olly_skills_writes() {
    const ID: &str = "11111111-1111-4111-8111-111111111111";
    for args in [
        &[
            "olly",
            "skills",
            "create",
            "--name",
            "x",
            "--description",
            "d",
            "--content-file",
            "Cargo.toml",
        ][..],
        &["olly", "skills", "update", ID, "--name", "x"],
        &["olly", "skills", "enable", ID],
        &["olly", "skills", "disable", ID, "--team"],
        &["olly", "skills", "delete", ID, "--team"],
    ] {
        assert_gated(args, &args.join(" "));
    }
}
