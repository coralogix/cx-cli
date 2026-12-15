//! `cx context` read commands against the agent context service. They need the
//! feature on for the test team; `CX_E2E_SKIP_CONTEXT=1` skips them.

use crate::harness;

const FLAG: &str = "CX_FEATURE_FLAG_AGENT_CONTEXT";
const FORMATS: [&str; 3] = ["text", "json", "toon"];

fn skip_context(test_name: &str) -> bool {
    if harness::require_creds(test_name).is_none() {
        return true;
    }
    if std::env::var("CX_E2E_SKIP_CONTEXT").is_ok_and(|v| !v.is_empty()) {
        eprintln!("[e2e] skipping {test_name}: CX_E2E_SKIP_CONTEXT is set");
        return true;
    }
    false
}

fn run_all_formats(test_name: &str, args: &[&str]) {
    if skip_context(test_name) {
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

#[test]
#[ignore]
fn context_settings_get() {
    if skip_context("context_settings_get") {
        return;
    }
    let out = harness::cx()
        .env(FLAG, "1")
        .args(["context", "settings", "get", "-o", "json"])
        .output()
        .expect("cx should run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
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
