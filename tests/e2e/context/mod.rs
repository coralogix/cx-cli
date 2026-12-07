use std::sync::OnceLock;

use crate::harness;

const FLAG: &str = "CX_FEATURE_FLAG_AGENT_CONTEXT";
const REQUIRED: &str = "CX_E2E_CONTEXT_REQUIRED";
const NOT_AVAILABLE: &str = "Agent context is not available in this environment.";
/// What the two messages for a team without the feature start with.
const DISABLED: &str = "Agent context is not enabled for this team";
const NOT_AVAILABLE_FOR_TEAM: &str = "Agent context is not available for this team";
/// The service in this environment predates the settings routes.
const NO_SETTINGS: &str = "Agent context settings are not available in this environment";
const FORMATS: [&str; 3] = ["text", "json", "toon"];

#[derive(Debug, PartialEq)]
enum Probe {
    Available,
    Skip,
    Fail(String),
}

fn decide(success: bool, stderr: &str, required: bool) -> Probe {
    if success {
        Probe::Available
    } else if ![NOT_AVAILABLE, DISABLED, NOT_AVAILABLE_FOR_TEAM]
        .iter()
        .any(|reason| stderr.contains(reason))
    {
        Probe::Fail(format!(
            "availability probe `cx context get` failed:\n{stderr}"
        ))
    } else if required {
        Probe::Fail(format!(
            "{REQUIRED}=1 but agent context is not available:\n{stderr}"
        ))
    } else {
        Probe::Skip
    }
}

fn available(test_name: &str) -> bool {
    if harness::require_creds(test_name).is_none() {
        return false;
    }
    static PROBE: OnceLock<Probe> = OnceLock::new();
    let probe = PROBE.get_or_init(|| {
        let out = harness::cx()
            .env(FLAG, "1")
            .args(["context", "get", "-o", "json"])
            .output()
            .expect("cx should run");
        let required = std::env::var(REQUIRED).is_ok_and(|v| v == "1");
        decide(
            out.status.success(),
            &String::from_utf8_lossy(&out.stderr),
            required,
        )
    });
    match probe {
        Probe::Available => true,
        Probe::Skip => {
            eprintln!(
                "[e2e] skipping {test_name}: agent context is not available in this environment"
            );
            false
        }
        Probe::Fail(msg) => panic!("{msg}"),
    }
}

fn run_all_formats(test_name: &str, args: &[&str]) {
    if !available(test_name) {
        return;
    }
    std::env::set_var(FLAG, "1");
    for format in FORMATS {
        let mut full = args.to_vec();
        full.extend(["-o", format]);
        if format == "json" {
            harness::run_ok_json(&full);
        } else {
            harness::run_ok_nonempty(&full);
        }
    }
}

#[test]
#[ignore]
fn context_get() {
    run_all_formats("context_get", &["context", "get"]);
}

#[test]
#[ignore]
fn context_get_subject() {
    run_all_formats("context_get_subject", &["context", "get", "service:e2e"]);
}

#[test]
#[ignore]
fn context_memories_list() {
    run_all_formats("context_memories_list", &["context", "memories", "list"]);
}

#[test]
#[ignore]
fn context_instructions_list() {
    run_all_formats(
        "context_instructions_list",
        &["context", "instructions", "list"],
    );
}

#[test]
#[ignore]
fn context_memories_search() {
    run_all_formats(
        "context_memories_search",
        &["context", "memories", "search", "error"],
    );
}

#[test]
#[ignore]
fn context_history() {
    run_all_formats("context_history", &["context", "history"]);
}

/// Runs wherever the service is routed, a team that has not enabled the feature included.
#[test]
#[ignore]
fn context_settings_get() {
    if harness::require_creds("context_settings_get").is_none() {
        return;
    }
    let out = harness::cx()
        .env(FLAG, "1")
        .args(["context", "settings", "get", "-o", "json"])
        .output()
        .expect("cx should run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains(NOT_AVAILABLE) || stderr.contains(NO_SETTINGS) {
        let required = std::env::var(REQUIRED).is_ok_and(|v| v == "1");
        assert!(
            !required,
            "{REQUIRED}=1 but there is no settings route:\n{stderr}"
        );
        eprintln!("[e2e] skipping context_settings_get: no settings route here");
        return;
    }
    assert!(out.status.success(), "{stderr}");
    let settings: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("settings as JSON");
    assert!(settings["enabled"].is_boolean(), "{settings}");
    for field in ["updated_at", "updated_by"] {
        assert!(settings.get(field).is_some(), "{field} missing: {settings}");
    }
}

// Writes (`create`, `update`, `delete`, `revert` for memories and
// instructions) are deliberately uncovered: they change shared team state
// and have no paired-undo plan.

#[test]
fn probe_success_is_available() {
    assert_eq!(decide(true, "", false), Probe::Available);
    assert_eq!(decide(true, "", true), Probe::Available);
}

#[test]
fn probe_not_available_skips() {
    assert_eq!(
        decide(false, &format!("Error: {NOT_AVAILABLE}"), false),
        Probe::Skip
    );
}

#[test]
fn probe_disabled_team_skips_unless_required() {
    for stderr in [
        format!("Error: {DISABLED}. Ask a team admin to enable it."),
        format!(
            "Error: {NOT_AVAILABLE_FOR_TEAM}. Contact Coralogix support if you expected it to be."
        ),
    ] {
        assert_eq!(decide(false, &stderr, false), Probe::Skip);
        assert!(matches!(decide(false, &stderr, true), Probe::Fail(_)));
    }
}

#[test]
fn probe_not_available_fails_when_required() {
    assert!(matches!(
        decide(false, &format!("Error: {NOT_AVAILABLE}"), true),
        Probe::Fail(_)
    ));
}

#[test]
fn probe_other_failure_fails() {
    assert!(matches!(
        decide(false, "Error: HTTP error: connection refused", false),
        Probe::Fail(_)
    ));
    assert!(matches!(
        decide(false, "Error: Authentication failed", true),
        Probe::Fail(_)
    ));
}
