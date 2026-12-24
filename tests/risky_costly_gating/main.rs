use assert_cmd::Command;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_home() -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("cx_test_{pid}_{id}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cx_with_config(home: &std::path::Path, config_toml: &str) -> Command {
    let cx_dir = home.join(".cx");
    fs::create_dir_all(&cx_dir).unwrap();
    fs::write(cx_dir.join("config.toml"), config_toml).unwrap();

    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", home);
    cmd
}

// ── Risky command gating ─────────────────────────────────────────────────────

#[test]
fn risky_disabled_blocks_iam_write() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "allow_risky_commands = false\n")
        .args([
            "iam",
            "api-keys",
            "delete",
            "abc",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Risky write operation blocked"),
        "stderr: {stderr}"
    );
}

#[test]
fn risky_disabled_allows_iam_read() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "allow_risky_commands = false\n")
        .args([
            "iam",
            "api-keys",
            "list",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("Risky write operation blocked"),
        "read command should not be blocked, stderr: {stderr}"
    );
}

#[test]
fn risky_disabled_blocks_archive_write() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "allow_risky_commands = false\n")
        .args([
            "archive",
            "metrics",
            "enable",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Risky write operation blocked"),
        "stderr: {stderr}"
    );
}

#[test]
fn risky_enabled_allows_iam_write() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "allow_risky_commands = true\n")
        .args([
            "iam",
            "api-keys",
            "delete",
            "abc",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("Risky write operation blocked"),
        "should not be blocked when enabled, stderr: {stderr}"
    );
}

// ── Olly gating ─────────────────────────────────────────────────────────────

#[test]
fn olly_disabled_blocks_olly_ask() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "olly_enabled = false\n")
        .args([
            "olly",
            "ask",
            "test question",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("disabled"), "stderr: {stderr}");
}

#[test]
fn olly_disabled_blocks_olly_interactions() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "olly_enabled = false\n")
        .args([
            "olly",
            "interactions",
            "get",
            "11111111-1111-4111-8111-111111111111",
            "22222222-2222-4222-8222-222222222222",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("disabled"), "stderr: {stderr}");
}

#[test]
fn olly_disabled_blocks_olly_artifacts() {
    for artifacts_args in [
        vec!["list"],
        vec!["get", "33333333-3333-4333-8333-333333333333"],
    ] {
        let tmp = temp_home();
        let output = cx_with_config(&tmp, "olly_enabled = false\n")
            .args(["olly", "artifacts"])
            .args(&artifacts_args)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{artifacts_args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("disabled"), "{artifacts_args:?}: {stderr}");
    }
}

#[test]
fn olly_enabled_allows_olly_artifacts() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "olly_enabled = true\n")
        .args([
            "olly",
            "artifacts",
            "list",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("disabled"),
        "should not be blocked when enabled, stderr: {stderr}"
    );
}

#[test]
fn olly_disabled_blocks_olly_scheduled_tasks() {
    let tmp = temp_home();
    for args in [&["list"][..], &["run", "task-1", "--yes"]] {
        let output = cx_with_config(&tmp, "olly_enabled = false\n")
            .args(["olly", "scheduled-tasks"])
            .args(args)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains("currently disabled"),
            "{args:?} should be blocked, stderr: {stderr}"
        );
    }
}

#[test]
fn olly_enabled_allows_olly_ask() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "olly_enabled = true\n")
        .args([
            "olly",
            "ask",
            "test question",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("disabled"),
        "should not be blocked when enabled, stderr: {stderr}"
    );
}

#[test]
fn olly_disabled_blocks_olly_chats_and_models() {
    let tmp = temp_home();
    for args in [
        &["olly", "chats", "list"][..],
        &[
            "olly",
            "chats",
            "get",
            "3f2b8c1e-7a4d-4e9b-9c2a-1d5e6f7a8b9c",
        ],
        &["olly", "models"],
    ] {
        let output = cx_with_config(&tmp, "olly_enabled = false\n")
            .args(args)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{args:?} should be blocked");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("disabled"), "{args:?} stderr: {stderr}");
    }
}

// ── Read-only config gating ──────────────────────────────────────────────────

#[test]
fn read_only_config_blocks_write() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "read_only = true\n")
        .args([
            "alerts",
            "create",
            "--from-file",
            "x.json",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
}

#[test]
fn read_only_config_allows_read() {
    let tmp = temp_home();
    let output = cx_with_config(&tmp, "read_only = true\n")
        .args(["alerts", "list", "--api-key", "fake", "--region", "us1"])
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("read-only mode"),
        "read command should not be blocked, stderr: {stderr}"
    );
}

// ── Default behavior (no config) ─────────────────────────────────────────────

#[test]
fn no_config_file_allows_everything() {
    let tmp = temp_home();
    // No config file at all - should default to permissive.
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", &tmp);
    let output = cmd
        .args([
            "iam",
            "api-keys",
            "delete",
            "abc",
            "--api-key",
            "fake",
            "--region",
            "us1",
        ])
        .output()
        .expect("failed to run cx");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("Risky write operation blocked"),
        "should not be blocked without config, stderr: {stderr}"
    );
    assert!(
        !stderr.contains("read-only mode"),
        "should not be read-only without config, stderr: {stderr}"
    );
}

#[test]
fn olly_disabled_blocks_olly_rules() {
    let tmp = temp_home();
    for args in [
        &["olly", "rules", "list"][..],
        &[
            "olly",
            "rules",
            "get",
            "11111111-1111-4111-8111-111111111111",
            "--team",
        ],
        &[
            "olly",
            "rules",
            "delete",
            "11111111-1111-4111-8111-111111111111",
            "--yes",
        ],
    ] {
        let output = cx_with_config(&tmp, "olly_enabled = false\n")
            .args(args)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{args:?} should be blocked");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("disabled"), "{args:?} stderr: {stderr}");
    }
}

#[test]
fn olly_disabled_blocks_olly_skills() {
    let tmp = temp_home();
    for args in [
        &["olly", "skills", "list"][..],
        &[
            "olly",
            "skills",
            "get",
            "11111111-1111-4111-8111-111111111111",
            "--team",
        ],
        &[
            "olly",
            "skills",
            "delete",
            "11111111-1111-4111-8111-111111111111",
            "--yes",
        ],
    ] {
        let output = cx_with_config(&tmp, "olly_enabled = false\n")
            .args(args)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{args:?} should be blocked");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("disabled"), "{args:?} stderr: {stderr}");
    }
}
