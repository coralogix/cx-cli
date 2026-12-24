//! `cx setup` and its hidden old name, `run` under `cx integrations`.

use assert_cmd::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn cx() -> Command {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let home = std::env::temp_dir().join(format!("cx_setup_test_{}_{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", home);
    cmd
}

fn stdout_of(args: &[&str]) -> String {
    let output = cx().args(args).output().expect("failed to run cx");
    assert!(
        output.status.success(),
        "cx {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn top_level_help_lists_setup() {
    let help = stdout_of(&["--help"]);
    assert!(
        help.contains("Guided setup of an integration, with progress the web app shows"),
        "{help}"
    );
}

#[test]
fn setup_help_lists_every_subcommand() {
    let help = stdout_of(&["setup", "--help"]);
    for sub in [
        "list", "get", "start", "name", "flow", "update", "reset", "open",
    ] {
        assert!(
            help.contains(&format!("\n  {sub} ")),
            "missing {sub}: {help}"
        );
    }
}

#[test]
fn old_name_is_hidden_but_still_works() {
    let help = stdout_of(&["integrations", "--help"]);
    assert!(!help.contains("\n  run "), "{help}");
    let list = stdout_of(&["integrations", "run", "list", "--help"]);
    assert!(list.contains("<INTEGRATION>"), "{list}");
}

#[test]
fn writes_are_blocked_in_read_only_mode_under_both_names() {
    for prefix in [&["setup"][..], &["integrations", "run"][..]] {
        for write in [
            &["reset", "claude-code", "a07e"][..],
            &["name", "claude-code", "a07e", "payments"][..],
        ] {
            let mut args: Vec<&str> = vec!["--read-only"];
            args.extend_from_slice(prefix);
            args.extend_from_slice(write);
            args.extend_from_slice(&["--yes", "--api-key", "fake", "--region", "us1"]);
            let output = cx().args(&args).output().expect("failed to run cx");
            assert!(!output.status.success(), "cx {}", args.join(" "));
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
        }
    }
}

#[test]
fn name_needs_a_name_or_clear_under_both_names() {
    for prefix in [&["setup"][..], &["integrations", "run"][..]] {
        let mut args: Vec<&str> = prefix.to_vec();
        args.extend_from_slice(&["name", "claude-code", "a07e"]);
        let output = cx().args(&args).output().expect("failed to run cx");
        assert!(!output.status.success(), "cx {}", args.join(" "));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("<NAME>"), "stderr: {stderr}");

        args.extend_from_slice(&["payments", "--clear"]);
        let output = cx().args(&args).output().expect("failed to run cx");
        assert!(!output.status.success(), "cx {}", args.join(" "));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("cannot be used with"), "stderr: {stderr}");
    }
}
