use serde_json::Value;

#[path = "../../src/main.rs"]
#[allow(dead_code)]
mod main_mod;

// Can't include main.rs directly due to #[tokio::main], so test via the binary.

#[test]
fn schema_outputs_valid_json_with_expected_commands() {
    let schema = schema("");

    let commands = schema["commands"]
        .as_array()
        .expect("commands should be an array");
    assert_eq!(commands.len(), 42, "expected 42 top-level commands");

    let names: Vec<&str> = commands
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();

    // Verify key merged/renamed commands exist
    assert!(names.contains(&"alerts"), "missing alerts");
    assert!(names.contains(&"datasets"), "missing datasets");
    assert!(names.contains(&"cases"), "missing cases");
    assert!(names.contains(&"iam"), "missing iam");
    assert!(names.contains(&"notifications"), "missing notifications");
    assert!(names.contains(&"webhooks"), "missing webhooks");
    assert!(names.contains(&"enrichments"), "missing enrichments");
    assert!(names.contains(&"integrations"), "missing integrations");
    assert!(names.contains(&"setup"), "missing setup");
    assert!(names.contains(&"deployments"), "missing deployments");
    assert!(names.contains(&"parsing-rules"), "missing parsing-rules");
    assert!(names.contains(&"configuration-groups"));
    assert!(names.contains(&"configuration-overlays"));
    assert!(names.contains(&"tco"), "missing tco");
    assert!(names.contains(&"usage"), "missing usage");
    assert!(names.contains(&"archive"), "missing archive");
    assert!(names.contains(&"schema"), "missing schema");
    assert!(names.contains(&"whoami"), "missing whoami");
    assert!(names.contains(&"docs"), "missing docs");
    assert!(names.contains(&"olly"), "missing olly");
    assert!(names.contains(&"ai-center"), "missing ai-center");
    assert!(names.contains(&"infra"), "missing infra");
    assert!(
        names.contains(&"service-catalog"),
        "missing service-catalog"
    );
    assert!(names.contains(&"profiling"), "missing profiling");
    assert!(names.contains(&"rum"), "missing rum");
    assert!(
        names.contains(&"product-analytics"),
        "missing product-analytics"
    );
    assert!(names.contains(&"datasets"), "missing datasets");
    assert!(names.contains(&"skills"), "missing skills");
    assert!(names.contains(&"init"), "missing init");

    // Verify old commands are gone
    assert!(
        !names.contains(&"search-by-value"),
        "search-by-value merged into search-fields"
    );
    assert!(!names.contains(&"alert-schedulers"));
    assert!(!names.contains(&"actions"));
    assert!(!names.contains(&"custom-enrichments"));
    assert!(!names.contains(&"connectors"));
    assert!(!names.contains(&"routers"));
    assert!(!names.contains(&"presets"));
    assert!(!names.contains(&"api-keys"));
    assert!(!names.contains(&"rule-groups"));
    assert!(!names.contains(&"tco-policies"));
    assert!(!names.contains(&"incidents"), "incidents was removed");

    // Verify alerts subcommands include schedulers
    let alerts = commands.iter().find(|c| c["name"] == "alerts").unwrap();
    let alert_subs: Vec<&str> = alerts["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(alert_subs.contains(&"list"));
    assert!(alert_subs.contains(&"suppression-rules"));

    for command_name in ["configuration-groups", "configuration-overlays"] {
        let command = commands
            .iter()
            .find(|command| command["name"] == command_name)
            .unwrap();
        let subcommands: Vec<&str> = command["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|subcommand| subcommand["name"].as_str().unwrap())
            .collect();
        assert_eq!(subcommands, ["list", "get", "create", "update", "archive"]);
    }

    let infra = commands.iter().find(|c| c["name"] == "infra").unwrap();
    let health_rules = infra["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|subcommand| subcommand["name"] == "health-rules")
        .expect("missing infra health-rules");
    let health_rules_subs: Vec<&str> = health_rules["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|subcommand| subcommand["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        health_rules_subs,
        ["list", "get", "create", "update", "delete", "enable", "disable", "policies"]
    );

    // Verify iam subcommands
    let iam = commands.iter().find(|c| c["name"] == "iam").unwrap();
    let iam_subs: Vec<&str> = iam["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(iam_subs.contains(&"api-keys"));
    assert!(iam_subs.contains(&"roles"));
    assert!(iam_subs.contains(&"scopes"));
    assert!(iam_subs.contains(&"users"));
    assert!(iam_subs.contains(&"groups"));
    assert!(iam_subs.contains(&"ip-access"));

    let product_analytics = commands
        .iter()
        .find(|c| c["name"] == "product-analytics")
        .unwrap();
    let product_analytics_subs: Vec<&str> = product_analytics["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        product_analytics_subs,
        [
            "applications",
            "views",
            "actions",
            "filter-values",
            "funnels",
            "pathways",
            "heatmaps",
            "settings"
        ]
    );

    // Verify docs subcommands
    let docs = commands.iter().find(|c| c["name"] == "docs").unwrap();
    let docs_subs: Vec<&str> = docs["subcommands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(docs_subs.contains(&"search"));
    assert!(docs_subs.contains(&"fetch"));

    // Regression (FORGE-125): schema must distinguish options from positionals
    // so agents build commands the CLI accepts.
    let alerts_subs = alerts["subcommands"].as_array().unwrap();

    // `alerts list --name` is an option, not a positional.
    let list = alerts_subs.iter().find(|s| s["name"] == "list").unwrap();
    let name_arg = list["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "name")
        .expect("alerts list should expose a 'name' argument");
    assert_eq!(
        name_arg["positional"], false,
        "alerts list --name must be reported as an option, not positional"
    );
    assert_eq!(
        name_arg["flag"], "--name",
        "alerts list --name must advertise its flag string"
    );

    // `alerts get <alert_id>` is a genuine positional with no flag.
    let get = alerts_subs.iter().find(|s| s["name"] == "get").unwrap();
    let id_arg = get["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "alert_id")
        .expect("alerts get should expose an 'alert_id' argument");
    assert_eq!(
        id_arg["positional"], true,
        "alerts get <alert_id> must be reported as positional"
    );
    assert!(
        id_arg.get("flag").is_none(),
        "positional args must not advertise a flag"
    );

    // Regression: `--agent-to-agent-mode` must be a plain boolean flag (no
    // value accepted) so schema-driven agent callers can't construct a
    // `--agent-to-agent-mode false` invocation that clap rejects.
    let olly = commands.iter().find(|c| c["name"] == "olly").unwrap();
    let olly_subs = olly["subcommands"].as_array().unwrap();
    let ask = olly_subs.iter().find(|s| s["name"] == "ask").unwrap();
    let a2a_arg = ask["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "agent_to_agent_mode")
        .expect("olly ask should expose an 'agent_to_agent_mode' argument");
    assert_eq!(
        a2a_arg["type"], "boolean",
        "agent_to_agent_mode must be reported as a boolean flag"
    );
}

#[test]
fn dashboard_file_help_preserves_input_contract_and_opt_in_guidance() {
    let cx = || std::process::Command::new(env!("CARGO_BIN_EXE_cx"));
    let output = cx().arg("schema").output().unwrap();
    assert!(output.status.success());
    let schema: Value = serde_json::from_slice(&output.stdout).unwrap();
    let dashboards = schema["commands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cmd| cmd["name"] == "dashboards")
        .unwrap();

    let request_id = "`requestId` envelope field is generated automatically";
    let replace_id = "must include the dashboard `id` field";
    let check_conflict = "Mutually exclusive with <DASHBOARD_ID>";
    for (name, requirements) in [
        ("create", &[request_id][..]),
        ("replace", &[request_id, replace_id][..]),
        ("check", &[check_conflict][..]),
    ] {
        let command = dashboards["subcommands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|cmd| cmd["name"] == name)
            .unwrap();
        let from_file = command["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|arg| arg["flag"] == "--from-file")
            .unwrap();
        let short_help = cx().args(["dashboards", name, "-h"]).output().unwrap();
        let long_help = cx().args(["dashboards", name, "--help"]).output().unwrap();
        assert!(short_help.status.success() && long_help.status.success());
        for guidance in [
            from_file["description"].as_str().unwrap(),
            std::str::from_utf8(&short_help.stdout).unwrap(),
            std::str::from_utf8(&long_help.stdout).unwrap(),
        ] {
            let guidance = guidance.split_whitespace().collect::<Vec<_>>().join(" ");
            for detail in [
                "bare dashboard document",
                "`{\"dashboard\": {...}}` wrapper",
                "colorOverrides only for explicitly requested series colors",
                "cx dashboards --help",
            ]
            .into_iter()
            .chain(requirements.iter().copied())
            {
                assert!(
                    guidance.contains(detail),
                    "{name} missing {detail}: {guidance}"
                );
            }
        }
    }

    let help = cx().args(["dashboards", "--help"]).output().unwrap();
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("SERIES_COLOR_RED_600"));
    assert!(help.contains("cx-dashboards skill"));
}

#[test]
fn root_help_lists_fleet_management_commands() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cx"))
        .arg("--help")
        .output()
        .expect("failed to run cx --help");

    assert!(output.status.success(), "cx --help failed");
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("Fleet Management:"), "help: {help}");
    assert!(help.contains("configuration-groups"), "help: {help}");
    assert!(help.contains("configuration-overlays"), "help: {help}");
}

/// `cx schema` with only the named experimental features on, whatever the
/// developer's own configuration says.
fn schema(experimental: &str) -> Value {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cx"))
        .arg("schema")
        .env("CX_EXPERIMENTAL", experimental)
        .env(
            "CX_HOME",
            std::env::temp_dir().join(format!("cx-schema-test-{}", std::process::id())),
        )
        .env("CX_NO_UPDATE_NOTIFIER", "1")
        .output()
        .expect("failed to run cx schema");
    assert!(output.status.success(), "cx schema failed");
    serde_json::from_slice(&output.stdout).expect("schema output is not valid JSON")
}

/// Every runnable command with its `read_only` value.
fn runnable_commands(node: &Value, path: &str, found: &mut Vec<(String, Value)>) {
    let children = node.get("commands").or_else(|| node.get("subcommands"));
    for command in children.and_then(Value::as_array).into_iter().flatten() {
        let name = command["name"].as_str().unwrap();
        let path = format!("{path} {name}").trim_start().to_string();
        if command.get("subcommands").is_none() {
            found.push((path.clone(), command["read_only"].clone()));
        }
        runnable_commands(command, &path, found);
    }
}

/// Callers let a `read_only` command run without asking the user, and a write
/// with an unknown verb looks like a read. So every read-only command is listed
/// in `read_only_commands.txt`, and a new one fails here until someone decides,
/// experimental ones included.
#[test]
fn schema_read_only_commands_are_reviewed() {
    let experimental: Vec<_> = coralogix_cli::experimental::FEATURES
        .iter()
        .map(|f| f.name)
        .collect();
    let mut commands = Vec::new();
    runnable_commands(&schema(&experimental.join(",")), "", &mut commands);
    let read_only: Vec<&str> = commands
        .iter()
        .filter(|(path, read_only)| {
            read_only
                .as_bool()
                .unwrap_or_else(|| panic!("{path} has no read_only value"))
        })
        .map(|(path, _)| path.as_str())
        .collect();
    let mut reviewed: Vec<&str> = include_str!("read_only_commands.txt").lines().collect();
    // Exists only in macOS builds, so the shared list can't hold it.
    if cfg!(target_os = "macos") {
        reviewed.push("profiles migrate");
    }

    let unreviewed: Vec<_> = read_only.iter().filter(|c| !reviewed.contains(c)).collect();
    assert!(
        unreviewed.is_empty(),
        "cx treats these commands as read-only: {unreviewed:?}. If one changes \
         anything, add it to WRITE_VERBS or WRITE_COMMANDS in src/safety.rs. If it \
         only reads, add it to tests/schema/read_only_commands.txt."
    );
    let stale: Vec<_> = reviewed.iter().filter(|c| !read_only.contains(c)).collect();
    assert!(
        stale.is_empty(),
        "remove from tests/schema/read_only_commands.txt: {stale:?}"
    );
}

#[test]
fn schema_marks_writes_and_lists_global_arguments() {
    let schema = schema("");
    let mut commands = Vec::new();
    runnable_commands(&schema, "", &mut commands);
    let read_only = |path: &str| {
        commands
            .iter()
            .find(|(command, _)| command == path)
            .unwrap_or_else(|| panic!("{path} is not in the schema"))
            .1
            .clone()
    };
    for write in ["alerts delete", "cases close", "cases comment", "olly ask"] {
        assert_eq!(read_only(write), false, "{write}");
    }
    for read in ["alerts list", "tco test", "whoami", "profiles delete"] {
        assert_eq!(read_only(read), true, "{read}");
    }

    let global = schema["global_arguments"].as_array().unwrap();
    let find = |flag: &str| {
        global
            .iter()
            .find(|argument| argument["flag"] == flag)
            .unwrap_or_else(|| panic!("{flag} is not a global argument"))
    };
    assert_eq!(find("--profile")["short"], "-p");
    assert_ne!(find("--profile")["type"], "boolean");
    assert_eq!(find("--yes")["type"], "boolean");
}
