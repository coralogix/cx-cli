use assert_cmd::Command;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_home() -> std::path::PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("cx_ro_test_{}_{id}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cx() -> Command {
    let mut cmd = Command::cargo_bin("cx").expect("cx binary should build");
    cmd.env("CX_HOME", temp_home());
    cmd
}

#[test]
fn read_only_flag_blocks_write_command() {
    let output = cx()
        .args([
            "--read-only",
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
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
    assert!(stderr.contains("--read-only flag"), "stderr: {stderr}");
}

#[test]
fn read_only_env_var_blocks_write_command() {
    let output = cx()
        .env("CX_READ_ONLY", "1")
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
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
    assert!(
        stderr.contains("CX_READ_ONLY environment variable"),
        "stderr: {stderr}"
    );
}

#[test]
fn read_only_flag_allows_read_command() {
    let output = cx()
        .args([
            "--read-only",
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
        !stderr.contains("read-only mode"),
        "read command should not be blocked, stderr: {stderr}"
    );
}

#[test]
fn read_only_flag_blocks_every_health_rule_write() {
    let writes: [&[&str]; 5] = [
        &["create", "--from-file", "/dev/null"],
        &[
            "update",
            "rule-id",
            "--update-mask",
            "name",
            "--from-file",
            "/dev/null",
        ],
        &["delete", "rule-id"],
        &["enable", "rule-id"],
        &["disable", "rule-id"],
    ];
    for write in writes {
        let output = cx()
            .args(["--read-only", "--yes", "infra", "health-rules"])
            .args(write)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{write:?} should be blocked");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("read-only mode"), "{write:?}: {stderr}");
    }
}

#[test]
fn read_only_flag_allows_health_rule_reads() {
    let reads: [&[&str]; 3] = [&["list"], &["get", "rule-id"], &["policies"]];
    for read in reads {
        let output = cx()
            .args(["--read-only", "infra", "health-rules"])
            .args(read)
            .args(["--api-key", "fake", "--region", "us1", "--help"])
            .output()
            .expect("failed to run cx");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("read-only mode"),
            "{read:?} should not be blocked, stderr: {stderr}"
        );
    }
}

#[test]
fn read_only_env_true_blocks_write() {
    let output = cx()
        .env("CX_READ_ONLY", "true")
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
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
}

#[test]
fn read_only_env_yes_blocks_write() {
    let output = cx()
        .env("CX_READ_ONLY", "yes")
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
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
}

fn context_under_read_only(args: &[&str]) -> String {
    let output = cx()
        .env_remove("CX_READ_ONLY")
        .env("CX_EXPERIMENTAL", "agent-context")
        .args([
            "--read-only",
            "--api-key",
            "fake",
            "--region",
            "http://127.0.0.1:9",
        ])
        .args(["context"])
        .args(args)
        .output()
        .expect("failed to run cx");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn read_only_blocks_context_writes() {
    let writes: [&[&str]; 5] = [
        &[
            "memories",
            "revert",
            "x",
            "--to-revision",
            "1",
            "--expected-revision",
            "2",
        ],
        &[
            "instructions",
            "revert",
            "x",
            "--to-revision",
            "1",
            "--expected-revision",
            "2",
        ],
        &[
            "memories",
            "update",
            "x",
            "--expected-revision",
            "1",
            "--title",
            "T",
        ],
        &["instructions", "delete", "x", "--expected-revision", "1"],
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
    ];
    for args in writes {
        let stderr = context_under_read_only(args);
        assert!(stderr.contains("read-only mode"), "{args:?}: {stderr}");
    }
}

#[test]
fn read_only_allows_context_reads() {
    let reads: [&[&str]; 5] = [
        &["get"],
        &["history"],
        &["memories", "list"],
        &["instructions", "get", "x"],
        &["memories", "revisions", "x"],
    ];
    for args in reads {
        let stderr = context_under_read_only(args);
        assert!(!stderr.contains("read-only mode"), "{args:?}: {stderr}");
        assert!(
            stderr.contains("error sending request"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn read_only_profile_blocks_writes() {
    let home = temp_home();
    let profile_dir = home.join(".cx").join("profiles");
    std::fs::create_dir_all(&profile_dir).unwrap();
    std::fs::write(
        profile_dir.join("readonly.toml"),
        "region = \"us1\"\nread_only = true\n",
    )
    .unwrap();

    let output = cx()
        .env("CX_HOME", &home)
        .args([
            "--profile",
            "readonly",
            "alerts",
            "create",
            "--from-file",
            "x.json",
        ])
        .output()
        .expect("failed to run cx");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
    assert!(
        stderr.contains(&profile_dir.join("readonly.toml").display().to_string()),
        "stderr: {stderr}"
    );
}

#[test]
fn default_read_only_profile_blocks_writes() {
    let home = temp_home();
    let cx_dir = home.join(".cx");
    let profile_dir = cx_dir.join("profiles");
    std::fs::create_dir_all(&profile_dir).unwrap();
    std::fs::write(
        cx_dir.join("config.toml"),
        "default_profile = \"readonly\"\n",
    )
    .unwrap();
    std::fs::write(
        profile_dir.join("readonly.toml"),
        "region = \"us1\"\nread_only = true\n",
    )
    .unwrap();

    let output = cx()
        .env("CX_HOME", home)
        .args(["alerts", "create", "--from-file", "x.json"])
        .output()
        .expect("failed to run cx");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
}

#[test]
fn read_only_flag_blocks_insight_types_archive_and_unarchive() {
    for verb in ["archive", "unarchive"] {
        let output = cx()
            .args([
                "--read-only",
                "service-catalog",
                "insight-types",
                verb,
                "--type",
                "no-slo",
                "--yes",
                "--api-key",
                "fake",
                "--region",
                "us1",
            ])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("read-only mode"), "{verb} stderr: {stderr}");
    }
}

#[test]
fn read_only_flag_blocks_product_analytics_writes() {
    for args in [
        vec!["product-analytics", "funnels", "delete", "1"],
        vec![
            "product-analytics",
            "settings",
            "update",
            "--enabled",
            "true",
        ],
    ] {
        let output = cx()
            .arg("--read-only")
            .args(&args)
            .args(["--api-key", "fake", "--region", "us1"])
            .output()
            .expect("failed to run cx");
        assert!(!output.status.success(), "{args:?} should be blocked");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("read-only mode"), "stderr: {stderr}");
    }
}

/// Commands that change something although their last word is not a write verb.
const WRITES_WITHOUT_A_WRITE_VERB: &[&[&str]] = &[
    &["cases", "comment", "abc", "--text", "hi"],
    &["olly", "ask", "hi"],
    &["notifications", "test", "connector"],
    &["notifications", "test", "destination"],
    &["notifications", "test", "preset"],
    &["integrations", "test", "--id", "abc"],
    &["integrations", "contextual-data", "test", "abc"],
    &["webhooks", "test", "abc"],
];

#[test]
fn read_only_flag_blocks_writes_without_a_write_verb() {
    for args in WRITES_WITHOUT_A_WRITE_VERB {
        let output = cx()
            .args(["--read-only", "--yes"])
            .args(*args)
            .args(["--api-key", "fake", "--region", "us1"])
            .write_stdin("{}")
            .output()
            .expect("failed to run cx");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?} should be blocked");
        assert!(stderr.contains("read-only mode"), "{args:?}: {stderr}");
    }
}

#[test]
fn read_only_profile_blocks_writes_without_a_write_verb() {
    let home = temp_home();
    let profiles = home.join(".cx").join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("ro.toml"),
        "region = \"us1\"\nread_only = true\n",
    )
    .unwrap();
    for args in WRITES_WITHOUT_A_WRITE_VERB {
        let output = Command::cargo_bin("cx")
            .expect("cx binary should build")
            .env("CX_HOME", &home)
            .args(["--profile", "ro", "--yes"])
            .args(*args)
            .write_stdin("{}")
            .output()
            .expect("failed to run cx");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{args:?} should be blocked");
        assert!(stderr.contains("read-only mode"), "{args:?}: {stderr}");
    }
}
